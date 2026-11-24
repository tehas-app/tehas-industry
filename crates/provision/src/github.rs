//! GitHub as industry asks it from the host and the laptop: through
//! github-client's ports (I4 slice 22b), one site per repository, each
//! made by the runner (`Runner::code_host_site`), so a test gives tehas's
//! fake `World` in its place.
//!
//! A release, a tag and a repository's tarball are read by the reader's
//! rule (`reader`): with no credential when the repository is public, else
//! as the App with a token that reads code (`Scope::Files`) over that one
//! repository alone. A laptop reads as the operator, with the token its
//! `gh` is signed in with, or as a stranger when it has none. Every token
//! goes in a request's header alone, never on a command line (AGENTS.md
//! rule 5).
//!
//! The App's own setup (its installation on an owner, its login) is
//! github-client's App setup (`github_client::app`), not a port.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use github_client::ports::{self, Handles};
use github_client::{Bytes, Client, Failure, Full, Http, Method};
use tehas_ports::{
    Actor, CommitId, FileName, Got, Outcome, ProjectName, Scope as PortScope, Secret, Site,
    TagName, Unread,
};

pub use github_client::app::{App, Scope};
pub use github_client::ports::Reach;

use crate::create::Runner;

/// The user agent GitHub requires.
pub const AGENT: &str = "industry";

/// How long one pass of a host command may take: a release's download,
/// the longest, had fifteen minutes in 1.x.
pub const PASS: Duration = Duration::from_secs(15 * 60);

/// The most bytes a release file or a tarball may be. It is held in
/// memory whole before it is written, so this is also what it may cost.
const DOWNLOAD_MAX: u64 = 1 << 30;

/// The site of `repo` acting as `reach`, as a host command makes it: on
/// the API root the runner names. What `Runner::code_host_site` gives
/// unless a test gives its own.
pub fn site<R: Runner + ?Sized>(r: &R, repo: &str, reach: Reach) -> Result<Arc<dyn Site>, String> {
    ports::command_site(AGENT, repo, reach, Some(&r.github_api()), PASS)
}

/// One pass over `repo`'s site as `reach`, `run` given its handles: the
/// outcome it fails with said after `what`, in our words.
fn pass<R, T>(
    r: &R,
    repo: &str,
    reach: Reach,
    what: &str,
    run: impl FnOnce(&Handles) -> Got<T> + Send + 'static,
) -> Result<T, String>
where
    R: Runner + ?Sized,
    T: Send + 'static,
{
    ports::on_own_runtime(|| r.code_host_site(repo, reach), ports::HOST, run)
        .map_err(|e| format!("{what}: {e}"))?
        .map_err(|o| format!("{what}: {}", o.line()))
}

/// Who reads a repository for `reach`: the operator or a stranger as they
/// are; for the App, a stranger when GitHub shows a stranger the
/// repository, else the App with a token that reads code over that one
/// repository alone. Any answer but a public repository counts as private,
/// so the token is asked for and the failure, if any, is that one's.
fn reader(h: &Handles, reach: &Reach) -> Actor {
    match reach {
        Reach::Operator(_) => Actor::Operator,
        Reach::Anonymous => Actor::Anonymous,
        Reach::App(_) => {
            let public = h
                .code_host(&Actor::Anonymous)
                .and_then(|mut c| c.facts())
                .is_ok_and(|f| f.public);
            if public {
                Actor::Anonymous
            } else {
                Actor::Ours(PortScope::Files)
            }
        }
    }
}

/// Whether a stranger can read `repo`: GitHub shows it with no credential.
/// Any other answer, or none, counts as private.
pub fn is_public<R: Runner + ?Sized>(r: &R, repo: &str) -> bool {
    pass(r, repo, Reach::Anonymous, "", |h| {
        h.code_host(&Actor::Anonymous)?.facts()
    })
    .is_ok_and(|f| f.public)
}

/// The installation of the App on `repo`'s owner (`owner/name`). Asked
/// every time: a host command makes one token and exits, so nothing is
/// kept to go stale.
pub fn installation<R: Runner + ?Sized>(r: &R, a: &App, repo: &str) -> Result<u64, String> {
    github_client::app::installation(&r.github_api(), AGENT, a, repo)
}

/// The login the App acts under, `<slug>[bot]`.
pub fn login<R: Runner + ?Sized>(r: &R, a: &App) -> Result<String, String> {
    github_client::app::login(&r.github_api(), AGENT, a)
}

/// The ports' scope of a 1.x scope's permissions: code read is `Files`,
/// an agent's is `Agent`, none is `Full`. Any other is no scope this
/// program mints: refused before any request (rule 2).
fn port_scope(scope: Option<&Scope>) -> Result<PortScope, String> {
    let Some(scope) = scope else {
        return Ok(PortScope::Full);
    };
    if scope.permissions == Scope::read(&[]).permissions {
        Ok(PortScope::Files)
    } else if scope.permissions == Scope::agents(&[]).permissions {
        Ok(PortScope::Agent)
    } else {
        Err("a token of permissions industry does not mint".to_owned())
    }
}

/// A token of the App's installation on `repo` (`owner/name`): to clone the
/// settings with, or for a host agent. Over `repo` alone, or over the
/// repositories `scope` names (of `repo`'s owner, `repo` among them), with
/// `scope`'s permissions, every permission of the installation when none.
/// GitHub decodes the App's JSON Web Token only under `Bearer`, so this
/// asks through github-client, never `gh`.
pub fn mint<R: Runner + ?Sized>(
    r: &R,
    a: &App,
    repo: &str,
    scope: Option<&Scope>,
) -> Result<String, String> {
    let what = format!("a token of the app's installation on {repo}");
    let ports_scope = port_scope(scope).map_err(|e| format!("{what}: {e}"))?;
    let owner = repo.split_once('/').map(|(o, _)| o).unwrap_or_default();
    let over: Vec<ProjectName> = scope
        .map(|s| s.repositories.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|n| ProjectName::new(format!("{owner}/{n}")))
        .collect();
    // A set of the one repository is the site's own: its token covers it.
    let alone = over.is_empty() || over.iter().all(|p| p.as_str() == repo);
    let token = pass(r, repo, Reach::App(a.clone()), &what, move |h| {
        let mut id = h.identity(&Actor::Ours(ports_scope))?;
        if alone {
            id.token(ports_scope)
        } else {
            id.token_over(ports_scope, &over)
        }
    })?;
    Ok(token.secret.expose().to_owned())
}

/// A token of the App's installation on `repo` (`owner/name`) that reads
/// its code and nothing else, over that repository alone.
pub fn mint_read<R: Runner + ?Sized>(r: &R, a: &App, repo: &str) -> Result<String, String> {
    let name = repo.split_once('/').map(|(_, n)| n).unwrap_or_default();
    mint(r, a, repo, Some(&Scope::read(&[name.to_owned()])))
}

/// How long `gh auth token` may take to say this machine's token.
const AMBIENT_BOUND: Duration = Duration::from_secs(20);

/// The token `gh` is signed in with on this machine, for a program run as
/// the operator: it travels in a request's header like any other, never on
/// a command line. None when `gh` has no sign-in, so the reads go as a
/// stranger's, which a public repository answers.
pub fn ambient_token<R: Runner + ?Sized>(r: &R) -> Option<String> {
    let args = ["auth".to_owned(), "token".to_owned()];
    let out = r.ask_within("gh", &args, AMBIENT_BOUND).ok()?;
    if !out.ok() {
        return None;
    }
    let token = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (!token.is_empty()).then_some(token)
}

/// Who a laptop reads as: the operator, with the token `gh` is signed in
/// with here, or a stranger when it has none.
pub fn ambient<R: Runner + ?Sized>(r: &R) -> Reach {
    match ambient_token(r) {
        Some(t) => Reach::Operator(Secret::new(t)),
        None => Reach::Anonymous,
    }
}

fn tag_of(tag: &str) -> Result<TagName, String> {
    TagName::new(tag).map_err(|_| format!("{tag:?} is not a tag"))
}

/// The tag of `repo`'s latest release, read by the reader's rule.
pub fn latest_release<R: Runner + ?Sized>(
    r: &R,
    repo: &str,
    reach: &Reach,
) -> Result<String, String> {
    let what = format!("the latest release of {repo}");
    let by = reach.clone();
    let latest = pass(r, repo, reach.clone(), &what, move |h| {
        let actor = reader(h, &by);
        h.code_host(&actor)?.latest_release()
    })?;
    latest
        .map(|release| release.tag.as_str().to_owned())
        .ok_or_else(|| format!("{what}: {repo} has no release"))
}

/// The names of the files `repo`'s release at `tag` carries, read by the
/// reader's rule. None when there is no release at `tag`, for a caller that
/// words that its own way.
pub fn release_files_if_any<R: Runner + ?Sized>(
    r: &R,
    repo: &str,
    tag: &str,
    reach: &Reach,
) -> Result<Option<Vec<String>>, String> {
    let what = format!("the release {tag} of {repo}");
    let name = tag_of(tag)?;
    let by = reach.clone();
    pass(r, repo, reach.clone(), &what, move |h| {
        let actor = reader(h, &by);
        match h.code_host(&actor)?.release(&name) {
            Ok(release) => Ok(Some(
                release
                    .files
                    .iter()
                    .map(|f| f.name.as_str().to_owned())
                    .collect(),
            )),
            Err(Outcome::NotFound) => Ok(None),
            Err(o) => Err(o),
        }
    })
}

/// The names of the files `repo`'s release at `tag` carries, read by the
/// reader's rule.
pub fn release_files<R: Runner + ?Sized>(
    r: &R,
    repo: &str,
    tag: &str,
    reach: &Reach,
) -> Result<Vec<String>, String> {
    release_files_if_any(r, repo, tag, reach)?.ok_or_else(|| format!("{repo} has no release {tag}"))
}

/// The file at `path`, made and given to `write`, or none left when
/// `write` fails. A file that could not be made here is no answer read.
fn into_file(path: &Path, write: impl FnOnce(&mut std::fs::File) -> Got<()>) -> Got<()> {
    let mut file = std::fs::File::create(path).map_err(|_| Outcome::Unread(Unread::Malformed))?;
    let wrote = write(&mut file);
    if wrote.is_err() {
        drop(file);
        let _ = std::fs::remove_file(path);
    }
    wrote
}

/// The files `names` of `repo`'s release at `tag`, each into `dir` under
/// its own name, read by the reader's rule in one pass. `dir` is made when
/// it is not there. A name that is no file name stops it before any read,
/// and one the release does not carry before any download. The credential
/// goes to GitHub's API alone, never to the storage it redirects a file to.
pub fn download_release<R: Runner + ?Sized>(
    r: &R,
    repo: &str,
    tag: &str,
    names: &[String],
    dir: &Path,
    reach: &Reach,
) -> Result<(), String> {
    let what = format!("the release {tag} of {repo}");
    let name = tag_of(tag)?;
    let mut files = Vec::with_capacity(names.len());
    for n in names {
        // The name becomes a file in `dir`, so it may not leave it.
        if n.is_empty() || n.contains('/') || n == "." || n == ".." {
            return Err(format!("{n:?} is not a file name"));
        }
        let file = FileName::new(n.as_str()).map_err(|_| format!("{n:?} is not a file name"))?;
        files.push((file, dir.join(n)));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let by = reach.clone();
    let missing = pass(r, repo, reach.clone(), &what, move |h| {
        let actor = reader(h, &by);
        let mut code = h.code_host(&actor)?;
        let carried = code.release(&name)?.files;
        if let Some((file, _)) = files
            .iter()
            .find(|(f, _)| !carried.iter().any(|c| c.name == *f))
        {
            return Ok(Some(file.as_str().to_owned()));
        }
        for (file, path) in files {
            into_file(&path, |f| code.download(&name, &file, DOWNLOAD_MAX, f))?;
        }
        Ok(None)
    })?;
    match missing {
        Some(file) => Err(format!("the release {tag} has no {file}")),
        None => Ok(()),
    }
}

/// The commit `repo`'s tag `tag` names, an annotated tag's object followed,
/// read by the reader's rule. No such tag is `None`.
pub fn resolve_tag<R: Runner + ?Sized>(
    r: &R,
    repo: &str,
    tag: &str,
    reach: &Reach,
) -> Result<Option<String>, String> {
    let what = format!("the tag {tag} of {repo}");
    let name = tag_of(tag)?;
    let by = reach.clone();
    pass(r, repo, reach.clone(), &what, move |h| {
        let actor = reader(h, &by);
        match h.code_host(&actor)?.resolve_tag(&name) {
            Ok(commit) => Ok(Some(commit.as_str().to_owned())),
            Err(Outcome::NotFound) => Ok(None),
            Err(o) => Err(o),
        }
    })
}

/// `repo`'s tarball at `commit` into the file `to`, read by the reader's
/// rule: its size. The credential goes to GitHub's API alone and never to
/// the storage it redirects to.
pub fn tarball<R: Runner + ?Sized>(
    r: &R,
    repo: &str,
    commit: &str,
    to: &Path,
    reach: &Reach,
) -> Result<u64, String> {
    let what = format!("the tarball of {repo} at {commit}");
    let at = CommitId::new(commit).map_err(|_| format!("{commit:?} is not a commit"))?;
    let to: PathBuf = to.to_owned();
    let by = reach.clone();
    pass(r, repo, reach.clone(), &what, move |h| {
        let actor = reader(h, &by);
        let mut code = h.code_host(&actor)?;
        into_file(&to, |f| code.archive(&at, DOWNLOAD_MAX, f))?;
        std::fs::metadata(&to)
            .map(|m| m.len())
            .map_err(|_| Outcome::Unread(Unread::Malformed))
    })
}

// What the concierge's setup still asks by 1.x's calls, until it moves
// onto the ports with the rest of service-containers (slice 22c): the
// App's client, the bridge for it, and an anonymous read of a repository.

/// The industry's one App, at the API root `r` names.
pub fn app<R: Runner + ?Sized>(r: &R, app: &App) -> Client {
    Client::new(AGENT, app.clone()).with_api(&r.github_api())
}

/// `work` run to its end from a program that is not async.
pub fn blocking<T: Send>(
    work: impl Future<Output = Result<T, String>> + Send,
) -> Result<T, String> {
    github_client::blocking(work).unwrap_or_else(|| Err("GitHub could not be asked".to_owned()))
}

/// An anonymous GET of `path` under the API root: its status and body. It
/// carries no credential, so it sees what a stranger sees.
pub fn get_anonymous<R: Runner + ?Sized>(r: &R, path: &str) -> Result<(u16, Bytes), String> {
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
