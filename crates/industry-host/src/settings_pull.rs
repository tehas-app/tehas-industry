//! The end of a settings pull that git stopped: `industry-pull.service`
//! runs `git pull --ff-only`, and only when that fails comes here. Git stops
//! at a change in the checkout even when it is the very change that comes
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
//! checkout alone, [`export`] writes that commit's files into a folder of
//! their own for the settings check, through an index of their own, and only a commit the check passed is
//! brought live, by [`bring`]. The refusal of one that did not pass is kept
//! in the pull's state folder ([`refuse`]), where the loop reads it
//! ([`refused`]).

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use provision::create::Runner;
use wire::{PULL_REFUSED, PullRefused};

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
    path: String,
    from: Option<Blob>,
    to: Option<Blob>,
    index: Held,
    folder: Held,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Held {
    Nothing,
    File(Blob),
    /// What no file's content is compared with: a link, a folder, a merge
    /// that is not finished.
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
        } else if !untouched {
            return Err(format!(
                "{} holds a change that is not the one that comes in",
                c.path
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
    finish_to(r, top, UPSTREAM)
}

/// [`finish`], to the commit `to` names rather than the upstream branch:
/// the commit [`fetch`] found and the settings check passed.
fn finish_to<R: Runner>(r: &R, top: &Path, to: &str) -> Result<Vec<String>, String> {
    let way =
        way(r, top, to).map_err(|e| format!("the settings checkout is left as it is: {e}"))?;
    way.go(r, top).map_err(|e| {
        // Git may have taken the index entries and then not have moved the
        // branch: a lock on it, a hook. They are not taken back, since a
        // person may have staged or begun something since, and the next run
        // goes on from them. What is staged is asked, not assumed.
        let staged = match changes(r, top, &way.from, &way.to) {
            Ok(now) => now
                .iter()
                .filter(|c| c.index.is(c.to.as_ref()))
                .map(|c| c.path.as_str())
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
    })
}

/// What a fetch found: the checkout already holds what is merged, or a
/// merged commit comes in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Comes {
    Nothing,
    Commit { live: String, to: String },
}

/// Fetch the checkout's upstream branch, as `git pull` would, with the
/// checkout's own settings and hooks, and say whether a commit comes in.
/// Only the upstream's ref moves: HEAD, the index and the files stay. A
/// checkout that holds a commit the repository does not, or follows no
/// branch, is an error, as `git pull --ff-only` makes it one, and so is
/// one where an operation of a person's is under way.
pub fn fetch<R: Runner>(r: &R, top: &Path) -> Result<Comes, String> {
    idle(r, top)?;
    let line = line(top, &[], &["fetch", "--quiet"]);
    let out = r
        .run(&line[0], &line[1..])
        .map_err(|e| format!("git fetch: {e}"))?;
    if !out.ok() {
        return Err(format!("git fetch: {}", out.failure()));
    }
    let (live, to) = ends(r, top, UPSTREAM)?;
    if own(r, top, &["merge-base", "--is-ancestor", &to, &live]).is_ok() {
        return Ok(Comes::Nothing);
    }
    own(r, top, &["merge-base", "--is-ancestor", &live, &to])
        .map_err(|e| format!("it holds a commit that the repository does not: {e}"))?;
    Ok(Comes::Commit { live, to })
}

/// Write the files of `commit` into `into`, which must not hold any yet,
/// through an index of their own: `git read-tree` into a file beside
/// `into`, then `git checkout-index` of every entry. The files are written
/// as a checkout writes them, so `into` holds every file of the commit as
/// the live checkout will hold it. The checkout's HEAD, index and files
/// are not touched, and no hook runs.
pub fn export<R: Runner>(r: &R, top: &Path, commit: &str, into: &Path) -> Result<(), String> {
    fs::create_dir_all(into).map_err(|e| format!("{}: {e}", into.display()))?;
    let mut index = into.as_os_str().to_owned();
    index.push(".index");
    let index = Path::new(&index).display().to_string();
    let env = [("GIT_INDEX_FILE".to_owned(), index.clone())];
    let prefix = format!("--prefix={}/", into.display());
    let done = own_env(r, top, &["read-tree", commit], &env)
        .and_then(|_| own_env(r, top, &["checkout-index", "--all", &prefix], &env))
        .map(|_| ());
    let _ = fs::remove_file(&index);
    done
}

/// Bring the checkout to `to`, a commit [`fetch`] found: the merge of a
/// pull, and when git stops at a change that is the very one that comes
/// in, [`finish`]'s way over it. Returns the files passed over that way.
pub fn bring<R: Runner>(r: &R, top: &Path, to: &str) -> Result<Vec<String>, String> {
    let line = line(top, &[], &["merge", "--ff-only", "--quiet", to]);
    let out = r
        .run(&line[0], &line[1..])
        .map_err(|e| format!("git merge: {e}"))?;
    if out.ok() {
        return Ok(Vec::new());
    }
    finish_to(r, top, to)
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
    /// The index entries to set, as `git update-index --cacheinfo` takes
    /// them.
    entries: Vec<String>,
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
    own(r, top, &["merge-base", "--is-ancestor", &from, &to])
        .map_err(|e| format!("it holds a commit that the repository does not: {e}"))?;
    let changes = changes(r, top, &from, &to)?;
    let here = already_here(&changes)?;
    Ok(Way {
        entries: here
            .iter()
            .filter(|c| !c.index.is(c.to.as_ref()))
            .filter_map(|c| c.to.as_ref().map(|b| (b, &c.path)))
            .map(|(b, path)| format!("{},{},{path}", b.mode, b.id))
            .collect(),
        files: here.iter().map(|c| c.path.clone()).collect(),
        from,
        to,
    })
}

/// Err names an operation of a person's that is under way in the checkout.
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
    Ok(())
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
            let mut words = vec!["update-index", "--add"];
            for e in &self.entries {
                words.extend(["--cacheinfo", e]);
            }
            own(r, top, &words)?;
        }
        // The merge of a pull, with the hooks and the settings it has there,
        // and git's own words where it stops.
        let line = line(top, &[], &["merge", "--ff-only", "--quiet", &self.to]);
        let out = r
            .run(&line[0], &line[1..])
            .map_err(|e| format!("git merge: {e}"))?;
        if !out.ok() {
            return Err(format!("git merge: {}", out.failure()));
        }
        Ok(self.files.clone())
    }
}

/// Every file that differs between two commits, with what the checkout
/// holds of it.
fn changes<R: Runner>(r: &R, top: &Path, from: &str, to: &str) -> Result<Vec<Change>, String> {
    let differ = own(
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
    let index = index(&own(r, top, &["ls-files", "--stage", "-z"])?)?;
    let mut out = Vec::new();
    let mut words = differ.split_terminator('\0');
    while let Some(head) = words.next() {
        let odd = || format!("git diff-tree answered {head:?}");
        let path = words.next().ok_or_else(odd)?.to_owned();
        let f: Vec<&str> = head.trim_start_matches(':').split(' ').collect();
        let [from_mode, to_mode, from_id, to_id, _] = f[..] else {
            return Err(odd());
        };
        out.push(Change {
            from: blob(from_mode, from_id),
            to: blob(to_mode, to_id),
            index: index.get(&path).cloned().unwrap_or(Held::Nothing),
            folder: in_folder(r, top, &path)?,
            path,
        });
    }
    Ok(out)
}

fn blob(mode: &str, id: &str) -> Option<Blob> {
    (mode != "000000").then(|| Blob {
        mode: mode.to_owned(),
        id: id.to_owned(),
    })
}

/// The index by path, from `git ls-files --stage -z`.
fn index(listed: &str) -> Result<BTreeMap<String, Held>, String> {
    let mut out = BTreeMap::new();
    for line in listed.split_terminator('\0') {
        let odd = || format!("git ls-files answered {line:?}");
        let (head, path) = line.split_once('\t').ok_or_else(odd)?;
        let f: Vec<&str> = head.split(' ').collect();
        let [mode, id, stage] = f[..] else {
            return Err(odd());
        };
        let held = match (stage, blob(mode, id)) {
            ("0", Some(b)) => Held::File(b),
            _ => Held::Other,
        };
        out.insert(path.to_owned(), held);
    }
    Ok(out)
}

/// What the folder holds at `path`: the name git gives the bytes as they
/// stand, with no filter of the checkout run over them.
fn in_folder<R: Runner>(r: &R, top: &Path, path: &str) -> Result<Held, String> {
    let mut at = top.to_owned();
    let mut parts = Path::new(path).components().peekable();
    while let Some(part) = parts.next() {
        at.push(part);
        let m = match fs::symlink_metadata(&at) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Held::Nothing),
            Err(e) => return Err(format!("{path}: {e}")),
        };
        // A folder on the way that is a link leads out of the checkout.
        if parts.peek().is_some() {
            if !m.is_dir() {
                return Ok(Held::Other);
            }
        } else if m.is_file() {
            let id = own(r, top, &["hash-object", "--no-filters", "--", path])?;
            let run = m.permissions().mode() & 0o100 != 0;
            return Ok(Held::File(Blob {
                mode: if run { "100755" } else { "100644" }.to_owned(),
                id: id.trim().to_owned(),
            }));
        }
    }
    Ok(Held::Other)
}

/// A question or a write of this module's own, which runs no hook: a plain
/// pull asks none of these, so no hook may see them.
fn own<R: Runner>(r: &R, top: &Path, words: &[&str]) -> Result<String, String> {
    own_env(r, top, words, &[])
}

/// [`own`], with `env` set for git.
fn own_env<R: Runner>(
    r: &R,
    top: &Path,
    words: &[&str],
    env: &[(String, String)],
) -> Result<String, String> {
    let quiet = [
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
    ];
    let line = line(top, &quiet, words);
    let what = format!("git {}", words[0]);
    let out = r
        .ask_env(&line[0], &line[1..], env)
        .map_err(|e| format!("{what}: {e}"))?;
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    // A path that is not text is compared with nothing.
    String::from_utf8(out.stdout).map_err(|_| format!("{what}: not UTF-8"))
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
                            path: "f".to_owned(),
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
                        // untouched one does not stop it.
                        let good = Change {
                            path: "g".to_owned(),
                            from: None,
                            to: Some(new.clone()),
                            index: Held::Nothing,
                            folder: Held::File(new.clone()),
                        };
                        let untouched = index.is(from.as_ref()) && folder.is(from.as_ref());
                        let both = already_here(&[good, c.clone()]).is_ok();
                        assert_eq!(both, pass || untouched, "{c:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn an_unfinished_merge_in_the_index_is_no_content() {
        let listed = ["100644 a 1\tf", "100644 b 2\tf", "100644 c 0\tg h"].join("\0");
        let index = index(&listed).unwrap();
        assert_eq!(index["f"], Held::Other);
        assert_eq!(index["g h"], Held::File(blob("100644", "c")));
    }
}
