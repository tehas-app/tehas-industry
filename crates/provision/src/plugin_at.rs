//! What a plugin's own repository says, asked before a person's yes (#3232):
//! the commit a version's tag is at, and the manifest at a commit. Both are
//! asked with no account and none of this machine's git settings, at the
//! address as it is written.

use std::path::Path;
use std::time::Duration;

use crate::create::{Runner, Scratch};
use crate::{Output, releases};

/// The manifest at the root of a plugin's repository, by the factory's name.
pub(crate) const MANIFEST: &str = "tehas-plugin.json";
/// The most bytes a manifest may have.
pub(crate) const MANIFEST_MAX: usize = 65_536;
/// How long a fetch may take.
const FETCH_BOUND: Duration = Duration::from_secs(60);
/// How git ends when it can't do what it is asked.
const GIT_REFUSED: i32 = 128;
/// More than an answer about one file has.
pub(crate) const LINE_MAX: usize = 1024;

/// The commit the tag of `version`, with no `v`, is at in `repo`, None when
/// it has no such tag. Err: the repository gave no answer.
pub fn tagged<R: Runner + ?Sized>(
    r: &R,
    repo: &str,
    version: &str,
) -> Result<Option<String>, String> {
    let tag = format!("v{version}");
    releases::told_tags(r, &[(repo, tag.clone())], FETCH_BOUND)
        .pop()
        .unwrap_or_else(|| Err(format!("the tag {tag:?} of {repo}: it was not asked")))
}

/// The bytes of the manifest of `repo` at `commit`. The commit alone is
/// fetched, to a folder of this run's own that is gone after, and nothing of
/// it is checked out or run.
pub fn manifest<R: Runner + ?Sized>(r: &R, repo: &str, commit: &str) -> Result<Vec<u8>, String> {
    let what = format!("{MANIFEST} of {repo} at {commit}");
    if !settings::is_commit(commit) {
        return Err(format!("{what}: that is no full commit"));
    }
    let dir = Scratch::new("plugin").map_err(|e| format!("{what}: a folder for it: {e}"))?;
    let git = Git {
        r,
        dir: &dir.0,
        what: &what,
        lent: &[],
    };
    git.fetch(repo, commit)?;
    read(&git, commit)
}

/// The bytes of the manifest at `commit`, which is in the folder of `git`.
pub(crate) fn read<R: Runner + ?Sized>(git: &Git<'_, R>, commit: &str) -> Result<Vec<u8>, String> {
    let listed = git.run(&["ls-tree", "-l", "-z", commit, "--", MANIFEST], LINE_MAX)?;
    let blob = blob_of(&listed).map_err(|why| format!("{}: {why}", git.what))?;
    git.run(&["cat-file", "blob", blob], MANIFEST_MAX)
}

/// The blob of the one file that `git ls-tree -l -z` listed, when it is a
/// plain file no longer than a manifest may be.
fn blob_of(listed: &[u8]) -> Result<&str, String> {
    let unread = || "git's answer does not read".to_owned();
    let listed = std::str::from_utf8(listed).map_err(|_| unread())?;
    if listed.is_empty() {
        return Err("there is no such file".to_owned());
    }
    let (facts, name) = listed
        .strip_suffix('\0')
        .and_then(|l| l.split_once('\t'))
        .ok_or_else(unread)?;
    let facts: Vec<&str> = facts.split_ascii_whitespace().collect();
    let [mode, _, blob, size] = facts[..] else {
        return Err(unread());
    };
    if name != MANIFEST || !settings::is_commit(blob) {
        return Err(unread());
    }
    if !matches!(mode, "100644" | "100755") {
        return Err("it is not a plain file".to_owned());
    }
    match size.parse::<usize>() {
        Ok(size) if size <= MANIFEST_MAX => Ok(blob),
        Ok(size) => Err(format!(
            "it has {size} bytes, and a manifest has {MANIFEST_MAX} at the most"
        )),
        Err(_) => Err(unread()),
    }
}

pub(crate) struct Git<'a, R: ?Sized> {
    pub(crate) r: &'a R,
    pub(crate) dir: &'a Path,
    /// Names what is asked in a failure.
    pub(crate) what: &'a str,
    /// What git is given beside [`releases::git_env`]: nothing, or the
    /// account of one fetch.
    pub(crate) lent: &'a [(String, String)],
}

impl<R: Runner + ?Sized> Git<'_, R> {
    /// Makes the folder a repository of this run's own. No template, so no
    /// hook or setting of this machine's comes with it.
    pub(crate) fn init(&self) -> Result<(), String> {
        self.run(&["init", "--quiet", "--bare", "--template="], LINE_MAX)?;
        Ok(())
    }

    /// The one commit `commit` of `repo`, without its history, in the folder.
    pub(crate) fn fetch(&self, repo: &str, commit: &str) -> Result<(), String> {
        self.init()?;
        self.run(
            &[
                "fetch",
                "--quiet",
                "--no-tags",
                "--no-recurse-submodules",
                "--no-write-fetch-head",
                "--depth=1",
                "--",
                repo,
                commit,
            ],
            LINE_MAX,
        )?;
        // A tag can name a folder, and a server can say what it likes.
        if self.run(&["cat-file", "-t", commit], LINE_MAX)? != b"commit\n" {
            return Err(format!("{}: that is no commit", self.what));
        }
        Ok(())
    }

    /// What git prints of `args` in the folder, `cap` bytes at the most. The
    /// settings are the factory's for a plugin's fetch, and the account is
    /// what `lent` holds, if anything.
    pub(crate) fn run(&self, args: &[&str], cap: usize) -> Result<Vec<u8>, String> {
        answer(self.what, self.asked(args, cap)?, cap)
    }

    /// [`Git::run`] of what is on this machine. Where git refuses, `refused`
    /// is said, and git's words, which may be the repository's, are not.
    pub(crate) fn here(&self, args: &[&str], cap: usize, refused: &str) -> Result<Vec<u8>, String> {
        let out = self.asked(args, cap)?;
        if out.status == Some(GIT_REFUSED) {
            return Err(format!("{}: {refused}", self.what));
        }
        answer(self.what, out, cap)
    }

    fn asked(&self, args: &[&str], cap: usize) -> Result<Output, String> {
        let what = self.what;
        let dir = self
            .dir
            .to_str()
            .ok_or_else(|| format!("{what}: the folder's name is not text"))?;
        let mut line = vec!["-C", dir];
        for config in [
            "credential.helper=",
            "protocol.allow=never",
            "protocol.https.allow=always",
            "http.followRedirects=false",
            "core.hooksPath=/dev/null",
            "fetch.recurseSubmodules=false",
            // One pack whatever the count, so the bound on a file holds, and
            // one thread, so the one on memory leaves room.
            "fetch.unpackLimit=1",
            "pack.threads=1",
            "gc.auto=0",
            "maintenance.auto=false",
        ] {
            line.extend(["-c", config]);
        }
        line.extend(args);
        let (program, args) = releases::held(&line, FETCH_BOUND);
        let bound = releases::ends_itself(FETCH_BOUND);
        let mut env = releases::git_env().to_vec();
        env.extend_from_slice(self.lent);
        self.r
            .ask_git(program, &args, &env, cap, bound)
            .map_err(|e| format!("{what}: git: {e}"))
    }
}

fn answer(what: &str, out: Output, cap: usize) -> Result<Vec<u8>, String> {
    if out.stdout.len() > cap {
        return Err(format!("{what}: git's answer is longer than {cap} bytes"));
    }
    if !out.ok() {
        let why = releases::why(&out, FETCH_BOUND);
        return Err(format!("{what}: git could not get it: {why}"));
    }
    Ok(out.stdout)
}

#[cfg(test)]
pub(crate) mod tests;
