//! The settings pull, and its end where git stopped it. The end first:
//! [`finish`] runs only when git's own fast-forward fails. Git stops at a
//! change in the checkout even when it is the very change that comes
//! in, as the tag `industry factory upgrade --tag` writes is once a person
//! has merged it (tehas-app/tehas-industry#3273).
//!
//! No file of the checkout is written for it. Git takes a fast-forward over
//! a changed file when the index already holds the file that comes in, and
//! then leaves the file itself alone. So the index entry is set, git moves
//! the branch, and at any cut between the two the file is as it was: the
//! next pull goes on from there. A person who changes the file meanwhile
//! keeps the change, as one that is not committed.
//!
//! One file that differs from what comes in stops it all before anything is
//! written, and the checkout stays as the pull left it.
//!
//! The pull itself is here too (tehas-app/tehas-industry#3458): [`fetch`]
//! brings the merged commit into the upstream branch's ref and leaves the
//! checkout alone, [`stage`] makes a copy of the checkout as that commit will
//! leave it for the settings check, and only a copy the check passed is
//! brought live, by [`bring`]. The refusal of one that did not pass is kept
//! in the pull's state folder ([`refuse`]), where the loop reads it
//! ([`refused`]). [`open`] holds the checkout for one pull at a time and
//! brings one that was cut to its end. A reader of the settings waits for the files of a pull
//! under way with [`unmoved`].

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use provision::create::Runner;
use wire::{PULL_REFUSED, PullRefused};

mod staged;

pub use staged::{bring, open, stage};

/// A file as git keeps it: its mode and the name of its content.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Blob {
    mode: String,
    id: String,
}

/// One file that differs between the checkout's commit and the one that
/// comes in, with what the index and the folder hold of it. None where it
/// is not there.
#[derive(Clone, Debug)]
struct Change {
    path: PathBuf,
    from: Option<Blob>,
    to: Option<Blob>,
    index: Held,
    folder: Held,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Held {
    Nothing,
    File(Blob),
    /// What no content is compared with: a folder, a merge that is not
    /// finished.
    Other,
}

impl Held {
    fn is(&self, blob: Option<&Blob>) -> bool {
        match (self, blob) {
            (Held::Nothing, None) => true,
            (Held::File(held), Some(blob)) => held == blob,
            _ => false,
        }
    }
}

/// The changes the folder already holds as they come in. Err names the
/// first file that is neither as the checkout's commit has it nor as it
/// comes in, by its content, its mode and what is staged of it; and says so
/// when there is no such change, since the pull then stopped for a reason
/// that is not this one's.
fn already_here(changes: &[Change]) -> Result<Vec<&Change>, String> {
    let mut here = Vec::new();
    for c in changes {
        let (from, to) = (c.from.as_ref(), c.to.as_ref());
        let untouched = c.index.is(from) && c.folder.is(from);
        let same = to.is_some() && c.folder.is(to) && (c.index.is(from) || c.index.is(to));
        if same {
            here.push(c);
        } else if to.is_none() && c.folder == Held::Nothing && c.index.is(from) {
            // A pull that was cut took it away: git goes on from there.
        } else if !untouched {
            return Err(format!(
                "{} holds a change that is not the one that comes in",
                c.path.display()
            ));
        }
    }
    if here.is_empty() {
        return Err("no change in it is one that comes in".to_owned());
    }
    Ok(here)
}

/// Bring the checkout at `top` to its upstream branch, as the pull before
/// this fetched it, over changes that are the ones that come in. Returns
/// the files it passed over; Err says how the checkout is left, and why.
/// It fetches nothing.
pub fn finish<R: Runner>(r: &R, top: &Path) -> Result<Vec<String>, String> {
    let way = way(r, top, UPSTREAM)
        .map_err(|e| format!("the settings checkout is left as it is: {e}"))?;
    way.go(r, top)
        .map_err(|e| did_not_move(r, top, &way.from, &way.to, &e))
}

/// What to say when `e` stopped git on the way to `to`.
///
/// Git may have taken the index entries and then not have moved the
/// branch: a lock on it, a hook. They are not taken back, since a person may
/// have staged or begun something since, and the next run goes on from
/// them. What is staged is asked, not assumed.
fn did_not_move<R: Runner>(r: &R, top: &Path, from: &str, to: &str, e: &str) -> String {
    let staged = match changes(r, top, from, to) {
        Ok(now) => now
            .iter()
            .filter(|c| c.index.is(c.to.as_ref()))
            .map(|c| c.path.display().to_string())
            .collect::<Vec<_>>()
            .join(", "),
        Err(e) => return format!("the settings checkout did not move: {e}"),
    };
    if staged.is_empty() {
        return format!("the settings checkout is left as it is: {e}");
    }
    format!(
        "the settings checkout did not move: {e}. Staged there now, as merged: {staged}. \
         A commit made there would take that in; the next settings pull goes on from it"
    )
}

/// What a fetch found: the checkout already holds what is merged, or a
/// merged commit comes in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Comes {
    Nothing,
    Commit { live: String, to: String },
}

/// Fetch the checkout's upstream branch, with the checkout's own settings
/// and hooks, and say whether a commit comes in.
/// Only the upstream's ref moves: HEAD, the index and the files stay. A
/// checkout that holds a commit the repository does not, or follows no
/// branch, is an error, as `git pull --ff-only` makes it one, and so is
/// one where an operation of a person's is under way.
///
/// The branch is asked for by its name, so one that the repository does not
/// have any more is an error too: a plain `git fetch` ends well without it
/// and leaves its ref as it was. Git writes what it fetched into the ref that
/// the remote's own settings name, which is the one `@{upstream}` reads.
pub fn fetch<R: Runner>(r: &R, top: &Path) -> Result<Comes, String> {
    idle(r, top)?;
    let follows = follows(r, top)?;
    let words = ["fetch", "--quiet", &follows.remote, &follows.branch];
    let line = line(top, &[], &words);
    let out = r
        .run(&line[0], &line[1..])
        .map_err(|e| format!("git fetch: {e}"))?;
    if !out.ok() {
        let step = follows.step(r, top);
        return Err(format!("git fetch: {}{step}", out.failure()));
    }
    let (live, to) = ends(r, top, UPSTREAM)?;
    if own(r, top, &["merge-base", "--is-ancestor", &to, &live]).is_ok() {
        return Ok(Comes::Nothing);
    }
    leads(r, top, &live, &to)?;
    Ok(Comes::Commit { live, to })
}

/// Err when the checkout's commit `live` is none of those before `to`, with
/// what a person does then.
fn leads<R: Runner>(r: &R, top: &Path, live: &str, to: &str) -> Result<(), String> {
    let led = own(r, top, &["merge-base", "--is-ancestor", live, to]);
    led.map(drop).map_err(|e| {
        format!(
            "it holds a commit that the repository does not: {e}. Merge that commit in the \
             repository. When nothing of it is wanted, take the checkout back to where the two \
             part, and the next pull goes on: git reset --keep $(git merge-base HEAD {UPSTREAM})"
        )
    })
}

/// What the checkout's branch follows.
struct Follows {
    remote: String,
    /// The branch in the repository, its whole name.
    branch: String,
    /// The ref here that keeps it.
    kept: String,
}

fn follows<R: Runner>(r: &R, top: &Path) -> Result<Follows, String> {
    let none = |e: String| format!("it is on no branch that follows one of the repository: {e}");
    let head = own(r, top, &["symbolic-ref", "HEAD"]).map_err(none)?;
    let ask = "--format=%(upstream:remotename)%00%(upstream:remoteref)%00%(upstream)";
    let said = own(r, top, &["for-each-ref", ask, head.trim()])?;
    let words: Vec<&str> = said.trim_end().split('\0').collect();
    match words[..] {
        [remote, branch, kept] if ![remote, branch, kept].contains(&"") => Ok(Follows {
            remote: remote.to_owned(),
            branch: branch.to_owned(),
            kept: kept.to_owned(),
        }),
        // Git's words for why there is none.
        _ => {
            let asked = own(r, top, &["rev-parse", "--symbolic-full-name", UPSTREAM]);
            Err(none(asked.err().unwrap_or_else(|| {
                format!("git for-each-ref answered {said:?}")
            })))
        }
    }
}

impl Follows {
    /// What a person does after a fetch that failed, where that can be told.
    /// It is asked, as git's words for it are not the same in each language.
    fn step<R: Runner>(&self, r: &R, top: &Path) -> String {
        let (remote, branch) = (&self.remote, &self.branch);
        let name = branch.strip_prefix("refs/heads/").unwrap_or(branch);
        let asked = line(top, &[], &["ls-remote", "--exit-code", remote, branch]);
        // 2: the repository answered, and has no such branch.
        if (r.ask(&asked[0], &asked[1..])).is_ok_and(|out| out.status == Some(2)) {
            return format!(
                ". The repository does not have the branch {name} any more, which the checkout \
                 follows, so nothing merged there arrives. Bring the branch back, or follow the \
                 one in its place, in the checkout: git fetch {remote} && git branch \
                 --set-upstream-to={remote}/<branch>"
            );
        }
        let lock = format!("{}.lock", self.kept);
        match own(r, top, &["rev-parse", "--git-path", &lock]) {
            Ok(at) if top.join(at.trim()).exists() => format!(
                ". {} is there: a git that was killed left it. Once no git runs there, remove it",
                top.join(at.trim()).display()
            ),
            _ => String::new(),
        }
    }
}

/// What `load` gives of the settings in `root` while no git run and no pull
/// is writing them: it waits for one that is, two seconds at most, and loads
/// again what changed while it loaded.
pub fn unmoved<T>(root: &Path, mut load: impl FnMut() -> T) -> T {
    for _ in 0..20 {
        let (before, git) = settings::files_now(root);
        if git != Ok(true) {
            let loaded = load();
            let (after, git) = settings::files_now(root);
            if after == before && git != Ok(true) {
                return loaded;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    load()
}

/// Keep `refusal` in the pull's state folder `state`, in place of any
/// before it.
pub fn refuse(state: &Path, refusal: &PullRefused) -> Result<(), String> {
    let at = state.join(PULL_REFUSED);
    let text = serde_json::to_vec_pretty(refusal).map_err(|e| format!("{}: {e}", at.display()))?;
    fs::create_dir_all(state).map_err(|e| format!("{}: {e}", state.display()))?;
    settings::write_atomic(&at, &text, 0o644).map_err(|e| format!("{}: {e}", at.display()))
}

/// Take the refusal away: the commit that comes in passed, or none comes.
pub fn clear(state: &Path) -> Result<(), String> {
    let at = state.join(PULL_REFUSED);
    match fs::remove_file(&at) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", at.display())),
    }
}

/// The refusal the pull keeps in `state`, None when it keeps none. One that
/// does not read is an error, never taken as none.
pub fn refused(state: &Path) -> Result<Option<PullRefused>, String> {
    let at = state.join(PULL_REFUSED);
    match fs::read(&at) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("{}: {e}", at.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", at.display())),
    }
}

/// What is to be done, decided with nothing written yet.
struct Way {
    from: String,
    to: String,
    /// The index entries to set, as `git update-index -z --index-info` takes
    /// them.
    entries: Vec<u8>,
    files: Vec<String>,
}

/// What git keeps while an operation of a person is under way: a merge, a
/// cherry-pick, a revert, several of them, a rebase or `git am`, a bisect.
/// Git has no one question for them all, but it says where each would be.
const UNDER_WAY: [(&str, &str); 7] = [
    ("MERGE_HEAD", "a merge"),
    ("CHERRY_PICK_HEAD", "a cherry-pick"),
    ("REVERT_HEAD", "a revert"),
    ("sequencer", "a cherry-pick or a revert"),
    ("rebase-merge", "a rebase"),
    ("rebase-apply", "a rebase or git am"),
    ("BISECT_LOG", "a bisect"),
];

/// The upstream branch's commit, as git names it.
const UPSTREAM: &str = "@{upstream}";

fn way<R: Runner>(r: &R, top: &Path, to: &str) -> Result<Way, String> {
    idle(r, top)?;
    let (from, to) = ends(r, top, to)?;
    leads(r, top, &from, &to)?;
    let changes = changes(r, top, &from, &to)?;
    let here = already_here(&changes)?;
    let mut entries = Vec::new();
    for c in here.iter().filter(|c| !c.index.is(c.to.as_ref())) {
        if let Some(b) = &c.to {
            entries.extend(format!("{} {}\t", b.mode, b.id).bytes());
            entries.extend(c.path.as_os_str().as_bytes());
            entries.push(0);
        }
    }
    Ok(Way {
        entries,
        files: here.iter().map(|c| c.path.display().to_string()).collect(),
        from,
        to,
    })
}

/// Err names an operation of a person's that is under way in the checkout,
/// or a file with a conflict that they have not settled. Such a conflict can
/// be the only mark: `git stash pop` leaves none of [`UNDER_WAY`]. Git's
/// merge stops at it as well.
fn idle<R: Runner>(r: &R, top: &Path) -> Result<(), String> {
    let mut words = vec!["rev-parse"];
    for (name, _) in UNDER_WAY {
        words.extend(["--git-path", name]);
    }
    let places = own(r, top, &words)?;
    let places: Vec<&str> = places.lines().collect();
    if places.len() != UNDER_WAY.len() {
        return Err(format!("git rev-parse answered {places:?}"));
    }
    for (place, (_, what)) in places.iter().zip(UNDER_WAY) {
        match fs::symlink_metadata(top.join(place)) {
            Ok(_) => return Err(format!("{what} is under way in it")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{place}: {e}")),
        }
    }
    let unmerged = own_bytes(r, top, &["ls-files", "--unmerged", "-z"])?;
    match index(&unmerged)?.keys().next() {
        Some(file) => Err(format!(
            "{} has a conflict in it that is not settled: put the file right, then git add it",
            file.display()
        )),
        None => Ok(()),
    }
}

/// The checkout's commit and the one `to` names, in full.
fn ends<R: Runner>(r: &R, top: &Path, to: &str) -> Result<(String, String), String> {
    let commit = |of: &str| {
        own(
            r,
            top,
            &["rev-parse", "--verify", &format!("{of}^{{commit}}")],
        )
        .map(|out| out.trim().to_owned())
    };
    let from = commit("HEAD").map_err(|e| format!("it has no commit: {e}"))?;
    let to = commit(to)
        .map_err(|e| format!("it is on no branch that follows one of the repository: {e}"))?;
    Ok((from, to))
}

impl Way {
    fn go<R: Runner>(&self, r: &R, top: &Path) -> Result<Vec<String>, String> {
        if !self.entries.is_empty() {
            // One write of the index for them all.
            let words = ["update-index", "-z", "--index-info"];
            given(r, top, &words, &self.entries)?;
        }
        moved(r, top, &["merge", "--ff-only", "--quiet", &self.to])?;
        Ok(self.files.clone())
    }
}

/// The command that moves the branch, with the hooks and the settings that it
/// has in the checkout, and git's own words where it stops.
fn moved<R: Runner>(r: &R, top: &Path, words: &[&str]) -> Result<(), String> {
    let what = format!("git {}", words[0]);
    let line = line(top, &[], words);
    let out = r
        .run(&line[0], &line[1..])
        .map_err(|e| format!("{what}: {e}"))?;
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    Ok(())
}

/// A file that differs between two commits.
struct Touched {
    path: PathBuf,
    from: Option<Blob>,
    to: Option<Blob>,
}

/// Every file that differs between two commits. A name is any bytes.
fn touched<R: Runner>(r: &R, top: &Path, from: &str, to: &str) -> Result<Vec<Touched>, String> {
    let differ = own_bytes(
        r,
        top,
        &[
            "diff-tree",
            "-r",
            "-z",
            "--raw",
            "--no-abbrev",
            "--no-renames",
            from,
            to,
        ],
    )?;
    let mut out = Vec::new();
    let mut words = differ.split(|b| *b == 0);
    while let Some(head) = words.next().filter(|head| !head.is_empty()) {
        let head = String::from_utf8_lossy(head);
        let odd = || format!("git diff-tree answered {head:?}");
        let path = PathBuf::from(OsStr::from_bytes(words.next().ok_or_else(odd)?));
        let f: Vec<&str> = head.trim_start_matches(':').split(' ').collect();
        let [from_mode, to_mode, from_id, to_id, _] = f[..] else {
            return Err(odd());
        };
        out.push(Touched {
            path,
            from: blob(from_mode, from_id),
            to: blob(to_mode, to_id),
        });
    }
    Ok(out)
}

/// Every file that differs between two commits, with what the checkout
/// holds of it.
fn changes<R: Runner>(r: &R, top: &Path, from: &str, to: &str) -> Result<Vec<Change>, String> {
    let index = index(&own_bytes(r, top, &["ls-files", "--stage", "-z"])?)?;
    let mut out = Vec::new();
    for t in touched(r, top, from, to)? {
        out.push(Change {
            index: index.get(&t.path).cloned().unwrap_or(Held::Nothing),
            folder: in_folder(r, top, &t.path)?,
            path: t.path,
            from: t.from,
            to: t.to,
        });
    }
    Ok(out)
}

/// Whether the file of `c` is the one it comes from once git's own
/// conversions are made, as git compares them.
fn cleaned<R: Runner>(r: &R, top: &Path, c: &Change) -> Result<bool, String> {
    let (Some(from), Held::File(held), Some(path)) = (&c.from, &c.folder, c.path.to_str()) else {
        return Ok(false);
    };
    let bytes = fs::read(top.join(path)).map_err(|e| format!("{path}: {e}"))?;
    let as_path = format!("--path={path}");
    let id = given(r, top, &["hash-object", "--stdin", &as_path], &bytes);
    Ok(held.mode == from.mode && id.is_ok_and(|id| id.trim_ascii() == from.id.as_bytes()))
}

fn blob(mode: &str, id: &str) -> Option<Blob> {
    (mode != "000000").then(|| Blob {
        mode: mode.to_owned(),
        id: id.to_owned(),
    })
}

/// The index by path, from `git ls-files --stage -z`.
fn index(listed: &[u8]) -> Result<BTreeMap<PathBuf, Held>, String> {
    let mut out = BTreeMap::new();
    for line in listed.split(|b| *b == 0).filter(|line| !line.is_empty()) {
        let odd = || format!("git ls-files answered {:?}", String::from_utf8_lossy(line));
        let tab = line.iter().position(|b| *b == b'\t').ok_or_else(odd)?;
        let head = String::from_utf8_lossy(&line[..tab]);
        let f: Vec<&str> = head.split(' ').collect();
        let [mode, id, stage] = f[..] else {
            return Err(odd());
        };
        let held = match (stage, blob(mode, id)) {
            ("0", Some(b)) => Held::File(b),
            _ => Held::Other,
        };
        out.insert(PathBuf::from(OsStr::from_bytes(&line[tab + 1..])), held);
    }
    Ok(out)
}

/// What the folder holds at `path`: the name git gives the bytes as they
/// stand, with no filter of the checkout run over them.
fn in_folder<R: Runner>(r: &R, top: &Path, path: &Path) -> Result<Held, String> {
    let mut at = top.to_owned();
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        at.push(part);
        let m = match fs::symlink_metadata(&at) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Held::Nothing),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        // A folder on the way that is a link leads out of the checkout.
        if parts.peek().is_some() {
            if !m.is_dir() {
                return Ok(Held::Other);
            }
        } else if m.is_file() || m.is_symlink() {
            // Git keeps where a link leads as its content.
            let bytes = match m.is_symlink() {
                true => fs::read_link(&at).map(|to| to.into_os_string().into_encoded_bytes()),
                false => fs::read(&at),
            };
            let bytes = bytes.map_err(|e| format!("{}: {e}", path.display()))?;
            let id = given(r, top, &["hash-object", "--stdin"], &bytes)?;
            let mode = match m.permissions().mode() & 0o100 != 0 {
                _ if m.is_symlink() => "120000",
                true => "100755",
                false => "100644",
            };
            return Ok(Held::File(Blob {
                mode: mode.to_owned(),
                id: String::from_utf8_lossy(&id).trim().to_owned(),
            }));
        }
    }
    Ok(Held::Other)
}

/// A question or a write of this module's own, which runs no hook: a plain
/// pull asks none of these, so no hook may see them.
fn own<R: Runner>(r: &R, top: &Path, words: &[&str]) -> Result<String, String> {
    let said = own_bytes(r, top, words)?;
    String::from_utf8(said).map_err(|_| format!("git {}: not UTF-8", words[0]))
}

/// [`own`], for an answer that names files.
fn own_bytes<R: Runner>(r: &R, top: &Path, words: &[&str]) -> Result<Vec<u8>, String> {
    own_set(r, top, &[], words, &[])
}

/// [`own_bytes`], with git's own flags `set` before the command and `env` set.
fn own_set<R: Runner>(
    r: &R,
    top: &Path,
    set: &[&str],
    words: &[&str],
    env: &[(String, String)],
) -> Result<Vec<u8>, String> {
    let line = line(top, &[&QUIET, set].concat(), words);
    said(words, r.ask_env(&line[0], &line[1..], env))
}

/// [`own_bytes`], with `stdin` on its standard input.
fn given<R: Runner>(r: &R, top: &Path, words: &[&str], stdin: &[u8]) -> Result<Vec<u8>, String> {
    let line = line(top, &QUIET, words);
    said(words, r.input(&line[0], &line[1..], stdin))
}

/// What git is told for a command that no hook may see.
const QUIET: [&str; 4] = [
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
];

fn said(words: &[&str], out: std::io::Result<provision::Output>) -> Result<Vec<u8>, String> {
    let what = format!("git {}", words[0]);
    let out = out.map_err(|e| format!("{what}: {e}"))?;
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    Ok(out.stdout)
}

/// The words of a git command in the checkout, the program first.
fn line(top: &Path, set: &[&str], words: &[&str]) -> Vec<String> {
    let top = top.display().to_string();
    let mut line = vec!["-C", top.as_str()];
    line.extend(set);
    line.extend(words);
    argv_owners::git_argv(&line)
        .into_iter()
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(mode: &str, id: &str) -> Blob {
        Blob {
            mode: mode.to_owned(),
            id: id.to_owned(),
        }
    }

    /// Every state of one file over two modes and three contents: `old`
    /// and `new` stand for what the two commits hold, `mine` for anything
    /// else.
    fn states() -> Vec<Held> {
        let mut out = vec![Held::Nothing, Held::Other];
        for mode in ["100644", "100755"] {
            for id in ["old", "new", "mine"] {
                out.push(Held::File(blob(mode, id)));
            }
        }
        out
    }

    /// The whole table: a file is passed over only when the folder holds
    /// what comes in and nothing else is staged of it, and what is neither
    /// that nor untouched stops the pull. So nothing that stands in the
    /// index or the folder alone is ever passed over.
    #[test]
    fn only_what_comes_in_is_passed_over() {
        let old = blob("100644", "old");
        let new = blob("100644", "new");
        for from in [None, Some(old)] {
            for to in [None, Some(new.clone())] {
                for index in states() {
                    for folder in states() {
                        let c = Change {
                            path: "f".into(),
                            from: from.clone(),
                            to: to.clone(),
                            index: index.clone(),
                            folder: folder.clone(),
                        };
                        let known = index.is(from.as_ref()) || index.is(to.as_ref());
                        let pass = to.is_some() && known && folder == Held::File(new.clone());
                        assert_eq!(
                            already_here(std::slice::from_ref(&c)).is_ok(),
                            pass,
                            "{c:?}"
                        );
                        // Beside a file that is passed over, only an
                        // untouched one does not stop it, or one that is
                        // gone already and goes.
                        let good = Change {
                            path: "g".into(),
                            from: None,
                            to: Some(new.clone()),
                            index: Held::Nothing,
                            folder: Held::File(new.clone()),
                        };
                        let untouched = index.is(from.as_ref()) && folder.is(from.as_ref());
                        let both = already_here(&[good, c.clone()]).is_ok();
                        let gone =
                            to.is_none() && index.is(from.as_ref()) && folder == Held::Nothing;
                        assert_eq!(both, pass || untouched || gone, "{c:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn an_unfinished_merge_in_the_index_is_no_content() {
        let listed = ["100644 a 1\tf", "100644 b 2\tf", "100644 c 0\tg h"].join("\0");
        let index = index(listed.as_bytes()).unwrap();
        assert_eq!(index[Path::new("f")], Held::Other);
        assert_eq!(index[Path::new("g h")], Held::File(blob("100644", "c")));
    }
}
