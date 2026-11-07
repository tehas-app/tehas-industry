//! The tags a rollout moved go back to the settings repository as one
//! commit on one new branch, from the laptop's own settings checkout. Never
//! from a host's: a `factory.toml` changed on a host makes its next factory
//! upgrade refuse and stops the fast-forward pull that brings it settings.
//!
//! The push credential is the laptop's own `gh auth token`. git gets it
//! through `GIT_ASKPASS`, a script in the run's private temporary directory
//! that asks `gh` again when git wants it, so the token is never in an
//! argument, an environment value, a log or a file.
//!
//! Opening the pull request is the caller's next step, not this one.

use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::run::Runner;

/// One factory as the rollout left it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovedFactory {
    /// The factory's name, as `settings::is_name` takes it.
    pub factory: String,
    /// The tag its `factory.toml` names now, as `settings::is_tag` takes it.
    pub from_tag: String,
    /// The tag the rollout moved it to.
    pub to_tag: String,
    /// False when the factory did not move: it stays out of the commit.
    pub moved: bool,
}

impl MovedFactory {
    /// Whether it goes into the commit.
    fn changed(&self) -> bool {
        self.moved && self.from_tag != self.to_tag
    }
}

/// What a push did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushOutcome {
    /// One commit on `branch`, pushed, carrying the tags of `commits`.
    Pushed {
        branch: String,
        commits: Vec<MovedFactory>,
    },
    /// No factory moved. Nothing was run: no commit, no branch, no push.
    NothingMoved,
}

impl PushOutcome {
    pub fn message(&self) -> String {
        match self {
            PushOutcome::Pushed { branch, commits } => {
                let names: Vec<&str> = commits.iter().map(|m| m.factory.as_str()).collect();
                format!("pushed {branch} with the tags of {}", names.join(", "))
            }
            PushOutcome::NothingMoved => {
                "no factory moved, so nothing is committed or pushed".to_owned()
            }
        }
    }

    pub fn code(&self) -> u8 {
        0
    }
}

/// Why a push stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushError {
    /// The checkout cannot take the commit as it is: a file has changes
    /// not committed, something is staged, it is not level with origin, it
    /// has no origin, or a record does not match it. Nothing was committed. Exit 78.
    CheckoutNotClean(String),
    /// `gh auth token` gave no token. No git command ran. Exit 78.
    NoCredential(String),
    /// A git command on the way to the commit failed. Exit 1.
    Git(String),
    /// The push itself failed; the commit is on the local branch. Exit 1.
    Push(String),
}

impl PushError {
    pub fn message(&self) -> String {
        match self {
            PushError::CheckoutNotClean(why) => format!("the settings checkout: {why}"),
            PushError::NoCredential(why) => {
                format!("no push credential: {why}; sign in with gh auth login first")
            }
            PushError::Git(why) => why.clone(),
            PushError::Push(why) => why.clone(),
        }
    }

    /// 78 for what was refused before anything changed, as for a setting
    /// industry cannot use; 1 for a command that failed.
    pub fn code(&self) -> u8 {
        match self {
            PushError::CheckoutNotClean(_) | PushError::NoCredential(_) => 78,
            PushError::Git(_) | PushError::Push(_) => 1,
        }
    }
}

impl std::fmt::Display for PushError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

/// The branch a run pushes: `industry-fleet/<industry>/<yyyymmdd-hhmm>`,
/// from `now` in UTC, so a run is found by when it ran.
pub fn branch(industry: &str, now: SystemTime) -> String {
    let secs = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let (y, m, d) = civil(days);
    let minute = secs % 86_400 / 60;
    format!(
        "industry-fleet/{industry}/{y:04}{m:02}{d:02}-{:02}{:02}",
        minute / 60,
        minute % 60
    )
}

/// The civil date of a day since the epoch, by Howard Hinnant's algorithm.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// `factories/<name>/factory.toml`, as the settings checkout names it.
pub fn factory_file(name: &str) -> String {
    format!("factories/{name}/factory.toml")
}

/// The askpass script. It holds no token: it asks `gh` when git asks it.
pub const ASKPASS: &str = "#!/bin/sh\ncase \"$1\" in\nUsername*) echo x-access-token ;;\n*) exec gh auth token ;;\nesac\n";

/// The read of the push credential.
pub fn token_read() -> Vec<String> {
    vec!["auth".to_owned(), "token".to_owned()]
}

/// A token is one word of visible ascii.
fn is_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic())
}

/// `text` with its top-level `tag = "<from>"` set to `to`. Fails unless
/// exactly one such line names `from`, so a record that does not match the
/// file never changes it.
pub fn retag(text: &str, from: &str, to: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len() + to.len());
    let mut found = 0;
    let mut top = true;
    for line in text.split_inclusive('\n') {
        let bare = line.trim();
        if bare.starts_with('[') {
            top = false;
        }
        let tag = top && bare.split_once('=').is_some_and(|(k, _)| k.trim() == "tag");
        if !tag {
            out.push_str(line);
            continue;
        }
        let value = bare.split_once('=').map(|(_, v)| v.trim()).unwrap_or("");
        if value != format!("\"{from}\"") {
            return Err(format!("it says tag = {value}, not {from:?}"));
        }
        found += 1;
        let end = if line.ends_with('\n') { "\n" } else { "" };
        out.push_str(&format!("tag = \"{to}\"{end}"));
    }
    match found {
        1 => Ok(out),
        0 => Err("it names no tag".to_owned()),
        _ => Err("it names the tag more than once".to_owned()),
    }
}

/// The run's private temporary directory, mode 0700, gone when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("industry-fleet-push-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Scratch(path))
    }

    /// The askpass script, made new at 0700: git runs it, and no one else
    /// may read or run it.
    fn askpass(&self) -> Result<PathBuf, String> {
        use std::io::Write;
        let path = self.0.join("askpass");
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        f.write_all(ASKPASS.as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn strings(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

/// The laptop's checkout, for its git commands.
struct Checkout<'a, R: Runner> {
    runner: &'a R,
    dir: String,
    /// The environment of a command that talks to origin.
    remote: Vec<(String, String)>,
}

impl<R: Runner> Checkout<'_, R> {
    fn git_args(&self, args: &[&str]) -> Vec<String> {
        let mut all = strings(&["-C", &self.dir]);
        all.extend(strings(args));
        all
    }

    /// A git command on the checkout alone.
    fn ask(&self, args: &[&str]) -> Result<crate::run::Output, String> {
        let line = format!("git {}", args.join(" "));
        self.runner
            .ask("git", &self.git_args(args))
            .map_err(|e| format!("{line}: {e}"))
    }

    /// A git command that talks to origin. Only `GIT_ASKPASS` gives it a
    /// credential: the helpers the laptop has configured are cleared.
    fn remote(&self, args: &[&str]) -> Result<crate::run::Output, String> {
        let line = format!("git {}", args.join(" "));
        let mut all = strings(&["-c", "credential.helper="]);
        all.extend(strings(args));
        self.runner
            .ask_env(
                "git",
                &self.git_args(&all.iter().map(String::as_str).collect::<Vec<_>>()),
                &self.remote,
            )
            .map_err(|e| format!("{line}: {e}"))
    }

    fn text(&self, args: &[&str]) -> Result<Result<String, String>, String> {
        let o = self.ask(args)?;
        Ok(if o.ok() {
            Ok(String::from_utf8_lossy(&o.stdout).trim().to_owned())
        } else {
            Err(o.failure())
        })
    }
}

/// Commit the tags of every factory in `moved` that moved to a new tag,
/// as one commit on a new branch of `checkout`, and push that branch to
/// the checkout's origin. The checkout is refused first unless it has an
/// origin, is level with origin's copy of its branch after one fetch, has
/// nothing staged, and has no change to any file the commit would touch.
/// It is left on its own branch afterwards.
pub fn push_moved(
    runner: &impl Runner,
    checkout: &Path,
    industry: &str,
    moved: &[MovedFactory],
    now: SystemTime,
) -> Result<PushOutcome, PushError> {
    let commits: Vec<MovedFactory> = moved.iter().filter(|m| m.changed()).cloned().collect();
    if commits.is_empty() {
        return Ok(PushOutcome::NothingMoved);
    }
    if !settings::is_name(industry) {
        return Err(PushError::CheckoutNotClean(format!(
            "{industry:?} is not an industry name"
        )));
    }
    for m in &commits {
        if !settings::is_name(&m.factory) {
            return Err(PushError::CheckoutNotClean(format!(
                "{:?} is not a factory name",
                m.factory
            )));
        }
        for tag in [&m.from_tag, &m.to_tag] {
            if !settings::is_tag(tag) {
                return Err(PushError::CheckoutNotClean(format!(
                    "{}: {tag:?} is not a release tag",
                    m.factory
                )));
            }
        }
    }
    let Some(dir) = checkout.to_str() else {
        return Err(PushError::CheckoutNotClean(format!(
            "{} is not a path git can be given",
            checkout.display()
        )));
    };

    let o = runner
        .ask_env(
            "gh",
            &token_read(),
            &[("GH_PROMPT_DISABLED".to_owned(), "1".to_owned())],
        )
        .map_err(|e| PushError::NoCredential(format!("gh auth token: {e}")))?;
    if !o.ok() {
        return Err(PushError::NoCredential(format!(
            "gh auth token failed: {}",
            o.failure()
        )));
    }
    // Checked, then dropped: git asks gh again through the script.
    if !is_token(String::from_utf8_lossy(&o.stdout).trim()) {
        return Err(PushError::NoCredential(
            "gh auth token printed no token".to_owned(),
        ));
    }
    drop(o);

    let scratch = Scratch::new().map_err(PushError::Git)?;
    let askpass = scratch.askpass().map_err(PushError::Git)?;
    let ck = Checkout {
        runner,
        dir: dir.to_owned(),
        remote: vec![
            ("GIT_ASKPASS".to_owned(), askpass.display().to_string()),
            ("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned()),
        ],
    };

    let git = PushError::Git;
    if ck
        .text(&["remote", "get-url", "origin"])
        .map_err(git)?
        .is_err()
    {
        return Err(PushError::CheckoutNotClean(format!(
            "{dir} has no remote origin"
        )));
    }
    let default = match ck.text(&["symbolic-ref", "--short", "HEAD"]).map_err(git)? {
        Ok(b) if !b.is_empty() => b,
        _ => {
            return Err(PushError::CheckoutNotClean(format!(
                "{dir} is not on a branch"
            )));
        }
    };
    let o = ck
        .remote(&["fetch", "--quiet", "origin", &default])
        .map_err(git)?;
    if !o.ok() {
        return Err(PushError::Git(format!(
            "git fetch origin {default} in {dir} failed: {}",
            o.failure()
        )));
    }
    let files: Vec<String> = commits.iter().map(|m| factory_file(&m.factory)).collect();
    for file in &files {
        let o = ck
            .ask(&["status", "--porcelain", "--", file])
            .map_err(git)?;
        if !o.ok() {
            return Err(PushError::Git(format!(
                "cannot check {file}: git status in {dir} failed: {}",
                o.failure()
            )));
        }
        if !o.stdout.is_empty() {
            return Err(PushError::CheckoutNotClean(format!(
                "{file} has changes that are not committed in {dir}; commit them or put them back first"
            )));
        }
    }
    // A change staged in another file would ride along on the switch to the
    // new branch and leave main's index without a word, so it refuses too.
    let o = ck.ask(&["diff", "--cached", "--quiet"]).map_err(git)?;
    match o.status {
        Some(0) => {}
        Some(1) => {
            return Err(PushError::CheckoutNotClean(format!(
                "{dir} has staged changes; commit them or unstage them first"
            )));
        }
        _ => {
            return Err(PushError::Git(format!(
                "cannot check the index: git diff --cached in {dir} failed: {}",
                o.failure()
            )));
        }
    }
    let upstream = format!("origin/{default}");
    let level = ck
        .text(&[
            "rev-list",
            "--left-right",
            "--count",
            &format!("HEAD...{upstream}"),
        ])
        .map_err(git)?
        .map_err(|e| PushError::Git(format!("cannot compare {default} with {upstream}: {e}")))?;
    let counts: Vec<&str> = level.split_whitespace().collect();
    match counts.as_slice() {
        ["0", "0"] => {}
        ["0", _] => {
            return Err(PushError::CheckoutNotClean(format!(
                "{default} in {dir} is behind {upstream}; pull it first"
            )));
        }
        _ => {
            return Err(PushError::CheckoutNotClean(format!(
                "{default} in {dir} is not level with {upstream} ({level}); it holds commits origin does not"
            )));
        }
    }

    // Every file is read and checked before any is written.
    let mut edits = Vec::new();
    for (m, file) in commits.iter().zip(&files) {
        let path = checkout.join(file);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| PushError::CheckoutNotClean(format!("{file}: {e}")))?;
        let new = retag(&text, &m.from_tag, &m.to_tag)
            .map_err(|e| PushError::CheckoutNotClean(format!("{file}: {e}")))?;
        edits.push((path, new));
    }

    let name = branch(industry, now);
    let o = ck.ask(&["switch", "--quiet", "-c", &name]).map_err(git)?;
    if !o.ok() {
        return Err(PushError::Git(format!(
            "git switch -c {name} in {dir} failed: {}",
            o.failure()
        )));
    }
    for (path, new) in &edits {
        std::fs::write(path, new)
            .map_err(|e| PushError::Git(format!("{}: {e}", path.display())))?;
    }
    let mut add = vec!["add", "--"];
    add.extend(files.iter().map(String::as_str));
    let o = ck.ask(&add).map_err(git)?;
    if !o.ok() {
        return Err(PushError::Git(format!(
            "git add in {dir} failed: {}",
            o.failure()
        )));
    }
    let message = commit_message(industry, &commits);
    // The pathspec makes it a commit of exactly these files, whatever else
    // the index holds.
    let mut commit = vec!["commit", "--quiet", "-m", &message, "--"];
    commit.extend(files.iter().map(String::as_str));
    let o = ck.ask(&commit).map_err(git)?;
    if !o.ok() {
        return Err(PushError::Git(format!(
            "git commit on {name} in {dir} failed: {}",
            o.failure()
        )));
    }
    // Back on its own branch, the checkout says what origin says until the
    // pull request is merged and pulled.
    let o = ck.ask(&["switch", "--quiet", &default]).map_err(git)?;
    if !o.ok() {
        return Err(PushError::Git(format!(
            "the commit is on {name}, but git switch {default} in {dir} failed: {}",
            o.failure()
        )));
    }
    let refspec = format!("refs/heads/{name}:refs/heads/{name}");
    let o = ck
        .remote(&["push", "--quiet", "origin", &refspec])
        .map_err(PushError::Push)?;
    if !o.ok() {
        return Err(PushError::Push(format!(
            "git push origin {name} from {dir} failed: {}; the commit is on the local branch {name}",
            o.failure()
        )));
    }
    Ok(PushOutcome::Pushed {
        branch: name,
        commits,
    })
}

/// The one commit's message: the industry, then each factory and its move.
pub fn commit_message(industry: &str, commits: &[MovedFactory]) -> String {
    let mut s = format!("industry-fleet: move the factories of {industry}\n\n");
    for m in commits {
        s.push_str(&format!("{}: {} to {}\n", m.factory, m.from_tag, m.to_tag));
    }
    s
}
