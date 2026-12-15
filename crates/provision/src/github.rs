//! GitHub as industry asks it from the host and the laptop: through
//! github-client's ports (I4 slice 22b), one site per repository, each
//! made by the runner (`Runner::code_host_site`), so a test gives tehas's
//! fake `World` in its place.
//!
//! A release, a tag and a repository's tarball are read by the reader's
//! rule (`reader`): with no credential when a stranger may read the
//! repository, else as the App with a token that reads code
//! (`Scope::Files`) over that one repository alone. A release read is the
//! exception for a public repository: it rides the installation's token
//! when one mints, so a host mid-install does not spend the anonymous
//! budget (sixty requests an hour for an address) on release files the
//! App's own budget covers, and stays the stranger's where the App has
//! no installation there. A laptop reads as the operator, with the token
//! its `gh` is signed in with, or as a stranger when it has none. Every
//! token goes in a request's header alone, never on a command line
//! (AGENTS.md rule 5). A read refused for a spent budget says the budget
//! that spent and when it refills, never a missing release.
//!
//! The App's own setup (its installation on an owner, its login) is
//! github-client's App setup (`github_client::app`), not a port.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use github_client::ports::{self, Handles};
use tehas_ports::{
    Actor, Caller, CodeHost, CommitId, Facts, FileName, Got, Outcome, ProjectName, Release,
    Scope as PortScope, Secret, Site, TagName, Unread,
};

pub use github_client::app::{App, Scope};
pub use github_client::ports::Reach;

use crate::create::Runner;

/// The user agent GitHub requires.
pub const AGENT: &str = "industry";

/// How long one pass of a host command may take: a release's download,
/// the longest, had fifteen minutes in 1.x.
pub const PASS: Duration = Duration::from_secs(15 * 60);

/// Which of GitHub's budgets a read under the reader's rule rode, kept by
/// a pass so that a refusal for a spent budget can say what spent and
/// when it refills, instead of reading as a missing release.
#[derive(Clone, Copy)]
enum Ride {
    /// A stranger's: the anonymous budget GitHub gives an address, sixty
    /// requests an hour.
    Anonymous,
    /// The App's installation's budget on the repository.
    App,
    /// The operator's account.
    Operator,
}

impl Ride {
    /// The words naming the budget.
    fn words(self) -> &'static str {
        match self {
            Ride::Anonymous => {
                "GitHub's anonymous budget for this address (sixty requests an hour)"
            }
            Ride::App => "GitHub's budget for the app's installation on the repository",
            Ride::Operator => "GitHub's budget for the operator's account",
        }
    }
}

/// What a pass rode, once its reader had picked: shared between the pass
/// and its words.
type Rode = Arc<Mutex<Option<Ride>>>;

/// The line a failed read ends with: a spent budget names the budget
/// that spent and when it refills, the refill time the adapter read from
/// the refusal's headers; any other outcome keeps its one line.
fn spent_line(o: Outcome, rode: &Rode) -> String {
    if let Outcome::Spent { until, .. } = o {
        let rode = rode.lock().unwrap_or_else(PoisonError::into_inner);
        let day = until.secs().rem_euclid(86_400);
        return format!(
            "{} is spent; it refills at {:02}:{:02} UTC",
            rode.unwrap_or(Ride::App).words(),
            day / 3600,
            (day % 3600) / 60,
        );
    }
    o.line().to_owned()
}

/// The most bytes a release file or a tarball may be. It is held in
/// memory whole before it is written, so this is also what it may cost.
const DOWNLOAD_MAX: u64 = 1 << 30;

/// The site of `repo` acting as `reach`, as a host command makes it: on
/// the API root the runner names. What `Runner::code_host_site` gives
/// unless a test gives its own.
pub fn site<R: Runner + ?Sized>(r: &R, repo: &str, reach: Reach) -> Result<Arc<dyn Site>, String> {
    ports::command_site(AGENT, repo, reach, Some(&r.github_api()), PASS)
}

/// One pass of a host command over `repo`'s site as `reach`, `run` given
/// its handles: the outcome it fails with said after `what`, in our words.
/// A pass whose reader picks its actor keeps what it rode in `rode`, so a
/// spent budget can name itself (`spent_line`).
fn pass<R, T>(
    r: &R,
    repo: &str,
    reach: Reach,
    what: &str,
    rode: &Rode,
    run: impl FnOnce(&Handles) -> Got<T> + Send + 'static,
) -> Result<T, String>
where
    R: Runner + ?Sized,
    T: Send + 'static,
{
    pass_of(r, repo, reach, ports::HOST, what, rode, run)
}

/// `pass` counted under `caller`.
fn pass_of<R, T>(
    r: &R,
    repo: &str,
    reach: Reach,
    caller: Caller,
    what: &str,
    rode: &Rode,
    run: impl FnOnce(&Handles) -> Got<T> + Send + 'static,
) -> Result<T, String>
where
    R: Runner + ?Sized,
    T: Send + 'static,
{
    ports::on_own_runtime(|| r.code_host_site(repo, reach), caller, run)
        .map_err(|e| format!("{what}: {e}"))?
        .map_err(|o| format!("{what}: {}", spent_line(o, rode)))
}

/// Who reads a repository for `reach`, and which budget that read rides
/// (kept in `rode` for the words of a spent budget): the operator or a
/// stranger as they are; for the App, a repository GitHub shows no
/// stranger is read as the App, so the token is asked for and the
/// failure, if any, is that one's. `release` tells a release read from
/// the rest: a release read of a repository a stranger may read rides
/// the installation's token when one mints, the anonymous budget being
/// sixty requests an hour for an address and a host mid-install not to
/// spend it on release files the App's own budget covers. Where the App
/// has no installation on the repository, and for the rest, a stranger
/// reads as a stranger.
fn reader(h: &Handles, reach: &Reach, rode: &Rode, release: bool) -> Actor {
    let mut rides = rode.lock().unwrap_or_else(PoisonError::into_inner);
    let mut read = |actor: Actor, ride: Ride| {
        *rides = Some(ride);
        actor
    };
    match reach {
        Reach::Operator(_) => read(Actor::Operator, Ride::Operator),
        Reach::Anonymous => read(Actor::Anonymous, Ride::Anonymous),
        Reach::App(_) => {
            let seen = h.code_host(&Actor::Anonymous).and_then(|mut c| c.facts());
            // Any answer that says the stranger may not read it counts
            // as private, so the token is asked for.
            let private =
                matches!(&seen, Ok(f) if !f.public) || matches!(&seen, Err(Outcome::NotFound));
            if private {
                return read(Actor::Ours(PortScope::Files), Ride::App);
            }
            if !release {
                // The rule as 1.x and 2.0 read a tag or a tarball: a
                // stranger's for a public repository, and any answer
                // but public counts as private.
                return if seen.is_ok() {
                    read(Actor::Anonymous, Ride::Anonymous)
                } else {
                    read(Actor::Ours(PortScope::Files), Ride::App)
                };
            }
            // The stranger's look refused for a spent budget is no
            // answer about the repository: the token then, and the
            // stranger's own refusal where there is none.
            match h
                .identity(&Actor::Ours(PortScope::Files))
                .and_then(|mut i| i.token(PortScope::Files))
            {
                Ok(_) => read(Actor::Ours(PortScope::Files), Ride::App),
                Err(_) => read(Actor::Anonymous, Ride::Anonymous),
            }
        }
    }
}

/// What GitHub shows a stranger of `repo`: `CodeHost::facts` as
/// `Actor::Anonymous`, with no credential, so it sees no more than a
/// stranger does. Err: no site could be made: why.
pub fn stranger_facts<R: Runner + ?Sized>(r: &R, repo: &str) -> Result<Got<Facts>, String> {
    ports::on_own_runtime(
        || r.code_host_site(repo, Reach::Anonymous),
        ports::HOST,
        |h| h.code_host(&Actor::Anonymous)?.facts(),
    )
}

/// Whether a stranger can read `repo`: GitHub shows it with no credential.
/// Any other answer, or none, counts as private.
pub fn is_public<R: Runner + ?Sized>(r: &R, repo: &str) -> bool {
    stranger_facts(r, repo).is_ok_and(|got| got.is_ok_and(|f| f.public))
}

/// The installation of the App on `repo`'s owner (`owner/name`), or
/// that it has none. Asked every time: a host command makes one token and
/// exits, so nothing is kept to go stale.
pub fn installation<R: Runner + ?Sized>(
    r: &R,
    a: &App,
    repo: &str,
) -> Result<github_client::app::Installation, String> {
    github_client::app::installation(&r.github_api(), AGENT, a, repo)
}

/// The login the App acts under, `<slug>[bot]`: the App's setup, asked
/// through the runner (`Runner::app_login`), so a test answers it.
pub fn login<R: Runner + ?Sized>(r: &R, a: &App) -> Result<String, String> {
    r.app_login(a)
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
/// The mint is counted under `caller`, the program that spends it.
/// GitHub decodes the App's JSON Web Token only under `Bearer`, so this
/// asks through github-client, never `gh`.
pub fn mint<R: Runner + ?Sized>(
    r: &R,
    a: &App,
    repo: &str,
    scope: Option<&Scope>,
    caller: Caller,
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
    let token = pass_of(
        r,
        repo,
        Reach::App(a.clone()),
        caller,
        &what,
        &Rode::default(),
        move |h| {
            let mut id = h.identity(&Actor::Ours(ports_scope))?;
            if alone {
                id.token(ports_scope)
            } else {
                id.token_over(ports_scope, &over)
            }
        },
    )?;
    Ok(token.secret.expose().to_owned())
}

/// A token of the App's installation on `repo` (`owner/name`) that reads
/// its code and nothing else, over that repository alone, for a host
/// command.
pub fn mint_read<R: Runner + ?Sized>(r: &R, a: &App, repo: &str) -> Result<String, String> {
    let name = repo.split_once('/').map(|(_, n)| n).unwrap_or_default();
    mint(
        r,
        a,
        repo,
        Some(&Scope::read(&[name.to_owned()])),
        ports::HOST,
    )
}

/// Make every label of tehas's table on the factory's repository `repo`
/// as the App `a`, and read the repository's marks back through the same
/// port: Ok when the read holds every row of the table. The read back
/// checks the names of the rows, a name compared ignoring ASCII case as
/// the site compares them: a repository that spells a row differently
/// passes `prepare`, which keeps the case the project's label has, and
/// `prepare` puts right its colour and text where they differ, which the
/// read does not look at. The table is the vendored
/// tehas copy, and the check is the port's own read. Err: a named cause
/// that says labels, names the repository and gives the why, the port's
/// own when the write failed and the labels it lacks when the read does
/// not hold a row. `prepare` makes or puts back only what differs, so a
/// second run on a repository that has them sends nothing. Called only
/// inside provision, on the create and the upgrade of an upstream
/// factory.
pub(crate) fn prepare_labels<R: Runner + ?Sized>(r: &R, a: &App, repo: &str) -> Result<(), String> {
    let what = format!("the labels of {repo}");
    let missing = pass(
        r,
        repo,
        Reach::App(a.clone()),
        &what,
        &Rode::default(),
        ports::prepare_labels,
    )?;
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{what}: the read of the repository's labels holds no {}",
        missing.join(", ")
    ))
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
    let rode = Rode::default();
    let seen = Arc::clone(&rode);
    let latest = pass(r, repo, reach.clone(), &what, &rode, move |h| {
        let actor = reader(h, &by, &seen, true);
        h.code_host(&actor)?.latest_release()
    })?;
    latest
        .map(|release| release.tag.as_str().to_owned())
        .ok_or_else(|| format!("{what}: {repo} has no release"))
}

/// `repo`'s published release at `tag`. A draft is no release here: the
/// release is found among the releases, drafts among them for a reader
/// who may see them, where 1.x's read by its tag never gave one. A
/// release still being made is not one to install.
fn published(code: &mut dyn CodeHost, tag: &TagName) -> Got<Release> {
    let release = code.release(tag)?;
    if release.draft {
        return Err(Outcome::NotFound);
    }
    Ok(release)
}

/// The names of the files `repo`'s release at `tag` carries, read by the
/// reader's rule. None when there is no published release at `tag`, for a
/// caller that words that its own way.
pub fn release_files_if_any<R: Runner + ?Sized>(
    r: &R,
    repo: &str,
    tag: &str,
    reach: &Reach,
) -> Result<Option<Vec<String>>, String> {
    let what = format!("the release {tag} of {repo}");
    let name = tag_of(tag)?;
    let by = reach.clone();
    let rode = Rode::default();
    let seen = Arc::clone(&rode);
    pass(r, repo, reach.clone(), &what, &rode, move |h| {
        let actor = reader(h, &by, &seen, true);
        match published(h.code_host(&actor)?.as_mut(), &name) {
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

/// What went wrong on this machine's own disk during a pass, said in
/// place of the port's outcome: a disk that is full or a folder that
/// cannot be written is no answer of GitHub's.
type Disk = Arc<Mutex<Option<String>>>;

/// A file being written: the first error of the disk kept in `disk`, and
/// the bytes it took counted.
struct Local {
    file: std::fs::File,
    part: PathBuf,
    disk: Disk,
    wrote: u64,
}

impl Local {
    fn fail(&self, e: &std::io::Error) {
        let mut disk = self.disk.lock().unwrap_or_else(PoisonError::into_inner);
        disk.get_or_insert_with(|| format!("{}: {e}", self.part.display()));
    }
}

impl Write for Local {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.file.write(buf).inspect_err(|e| self.fail(e))?;
        self.wrote += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush().inspect_err(|e| self.fail(e))
    }
}

/// The file at `path`, written by `write` to `<path>.part` and renamed to
/// `path` once whole, so a download cut short never leaves a file that
/// looks finished: the bytes written. A failure of the disk is kept in
/// `disk`.
fn into_file(path: &Path, disk: &Disk, write: impl FnOnce(&mut dyn Write) -> Got<()>) -> Got<u64> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let file = match std::fs::File::create(&part) {
        Ok(f) => f,
        Err(e) => {
            let mut d = disk.lock().unwrap_or_else(PoisonError::into_inner);
            d.get_or_insert_with(|| format!("{}: {e}", part.display()));
            return Err(Outcome::Unread(Unread::Malformed));
        }
    };
    let mut local = Local {
        file,
        part: part.clone(),
        disk: Arc::clone(disk),
        wrote: 0,
    };
    let wrote = write(&mut local)
        .and_then(|()| {
            local
                .file
                .sync_all()
                .inspect_err(|e| local.fail(e))
                .map_err(|_| Outcome::Unread(Unread::Malformed))
        })
        .and_then(|()| {
            std::fs::rename(&part, path)
                .inspect_err(|e| local.fail(e))
                .map_err(|_| Outcome::Unread(Unread::Malformed))
        });
    let bytes = local.wrote;
    drop(local);
    if wrote.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    wrote.map(|()| bytes)
}

/// `pass` for a pass that writes files: a failure of this machine's disk
/// is said as itself, never as the port's outcome it ended the pass with.
fn pass_to_disk<R, T>(
    r: &R,
    repo: &str,
    reach: Reach,
    what: &str,
    rode: &Rode,
    run: impl FnOnce(&Handles, &Disk) -> Got<T> + Send + 'static,
) -> Result<T, String>
where
    R: Runner + ?Sized,
    T: Send + 'static,
{
    let disk = Disk::default();
    let seen = Arc::clone(&disk);
    let answer = pass(r, repo, reach, what, rode, move |h| run(h, &seen));
    let disk = disk.lock().unwrap_or_else(PoisonError::into_inner).take();
    match (answer, disk) {
        (Err(_), Some(e)) => Err(format!("{what}: {e}")),
        (answer, _) => answer,
    }
}

/// The files `names` of `repo`'s release at `tag`, each into `dir` under
/// its own name, read by the reader's rule in one pass. `dir` is made when
/// it is not there. A draft is no release: not found. A name that is no file name stops it before any read,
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
    let rode = Rode::default();
    let seen = Arc::clone(&rode);
    let missing = pass_to_disk(r, repo, reach.clone(), &what, &rode, move |h, disk| {
        let actor = reader(h, &by, &seen, true);
        let mut code = h.code_host(&actor)?;
        let carried = published(code.as_mut(), &name)?.files;
        if let Some((file, _)) = files
            .iter()
            .find(|(f, _)| !carried.iter().any(|c| c.name == *f))
        {
            return Ok(Some(file.as_str().to_owned()));
        }
        for (file, path) in files {
            into_file(&path, disk, |f| {
                code.download(&name, &file, DOWNLOAD_MAX, f)
            })?;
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
    let rode = Rode::default();
    let seen = Arc::clone(&rode);
    pass(r, repo, reach.clone(), &what, &rode, move |h| {
        let actor = reader(h, &by, &seen, false);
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
    let rode = Rode::default();
    let seen = Arc::clone(&rode);
    pass_to_disk(r, repo, reach.clone(), &what, &rode, move |h, disk| {
        let actor = reader(h, &by, &seen, false);
        let mut code = h.code_host(&actor)?;
        into_file(&to, disk, |f| code.archive(&at, DOWNLOAD_MAX, f))
    })
}
