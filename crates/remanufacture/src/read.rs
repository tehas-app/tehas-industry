//! Reading a product from a local clone with git, read only: no fetch, no
//! checkout, nothing written to the clone. [`Product::open`] checks the
//! clone before anything is counted, so a clone that is not the factory's,
//! or cannot be read whole, stops the count.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use bounded::{Kill, Out};
use port_site::entry::{project_of_remote, web_host};

use crate::{At, Module, Seconds};

/// How long one git read of the clone may take. A read of a large history
/// takes minutes at most; past this the git is hung, on a lock or a disk,
/// and the count stops with a line to report instead of waiting for ever.
pub const GIT_BOUND: Duration = Duration::from_secs(10 * 60);

/// The most that is read of one answer of git: a list of every file or commit
/// of a large history fits.
const GIT_MAX: usize = 256 << 20;

/// Why a count stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The clone was refused before anything was counted.
    Refused(String),
    /// git failed, or answered what could not be read, while counting.
    Failed(String),
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stop::Refused(s) | Stop::Failed(s) => f.write_str(s),
        }
    }
}

/// A git read that gave no answer: the bound ended it, or git failed.
enum Git {
    Hung(String),
    Failed(String),
}

impl From<Git> for Stop {
    fn from(g: Git) -> Stop {
        match g {
            Git::Hung(why) | Git::Failed(why) => Stop::Failed(why),
        }
    }
}

/// A clone checked to be `repo`'s, whole, with the commit to read.
pub struct Product {
    dir: PathBuf,
    git: String,
    bound: Duration,
    pub at: At,
}

impl Product {
    /// The clone at `dir`, checked to be a full clone whose `origin` is
    /// GitHub's `repo`, at its newest release tag or, with none, at the
    /// branch `origin/HEAD` names.
    pub fn open(dir: &Path, repo: &str) -> Result<Self, Stop> {
        Self::open_with(dir, repo, argv_owners::GIT_PROGRAM, GIT_BOUND)
    }

    /// [`Product::open`] with another git program, each of whose reads may
    /// take at most `bound`.
    pub fn open_with(dir: &Path, repo: &str, git: &str, bound: Duration) -> Result<Self, Stop> {
        let at = dir.display();
        let mut p = Product {
            dir: dir.to_path_buf(),
            git: git.to_owned(),
            bound,
            at: At {
                kind: "branch",
                name: String::new(),
                commit: String::new(),
            },
        };
        let refused = |why: String| Stop::Refused(format!("{at}: {why}"));
        // A git that failed says something of the clone, so it is refused. One
        // the bound ended says nothing of it: the count failed, and the clone
        // is not called a bad setting.
        let stop = |g: Git, why: &dyn Fn(String) -> String| match g {
            Git::Hung(w) => Stop::Failed(format!("{at}: {w}")),
            Git::Failed(w) => refused(why(w)),
        };
        let top = p
            .text(&["rev-parse", "--is-inside-work-tree", "--is-bare-repository"])
            .map_err(|g| stop(g, &|e| format!("not a git clone: {e}")))?;
        if !top.lines().any(|l| l == "true") {
            return Err(refused("not a git clone".into()));
        }
        let shallow = p
            .text(&["rev-parse", "--is-shallow-repository"])
            .map_err(|g| stop(g, &|e| e))?;
        if shallow.trim() != "false" {
            return Err(refused(
                "a shallow clone: its history is cut, so ages would be wrong".into(),
            ));
        }
        let url = p
            .text(&["remote", "get-url", "origin"])
            .map_err(|g| stop(g, &|e| format!("no origin: {e}")))?;
        match project_of_remote(&url) {
            Some(r) if r.as_str().eq_ignore_ascii_case(repo) => {}
            _ => {
                return Err(refused(format!(
                    "origin {:?} is not {}/{repo}",
                    url.trim(),
                    web_host()
                )));
            }
        }
        let tags = p
            .text(&["tag", "--list", "v*"])
            .map_err(|g| stop(g, &|e| e))?;
        let (kind, name, rev) = match queue::milestone::newest_final(tags.lines()) {
            Some(tag) => ("tag", tag.to_owned(), format!("refs/tags/{tag}^{{commit}}")),
            None => {
                let head = p
                    .text(&["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"])
                    .map_err(|g| {
                        stop(g, &|_| {
                            "no release tag, and origin/HEAD names no default branch".into()
                        })
                    })?;
                let head = head.trim().to_owned();
                let name = head
                    .strip_prefix("refs/remotes/origin/")
                    .unwrap_or(&head)
                    .to_owned();
                ("branch", name, format!("{head}^{{commit}}"))
            }
        };
        let commit = p
            .text(&["rev-parse", "--verify", "--quiet", &rev])
            .map_err(|g| stop(g, &|_| format!("{kind} {name} names no commit")))?;
        p.at = At {
            kind,
            name,
            commit: commit.trim().to_owned(),
        };
        Ok(p)
    }

    /// The modules at the commit read, `depth` levels deep, with the commits
    /// made at or after `since` counted.
    pub fn modules(&self, depth: u8, since: Seconds) -> Result<Vec<Module>, Stop> {
        let tree = self.bytes(&["ls-tree", "-r", "-z", "--full-tree", &self.at.commit])?;
        // Each entry: "<mode> <type> <oid>\t<path>". Only blobs: a submodule
        // is another product, and a symlink holds no code of its own.
        let mut blobs: Vec<(String, String)> = Vec::new();
        for entry in tree.split(|&b| b == 0).filter(|e| !e.is_empty()) {
            let entry = String::from_utf8_lossy(entry);
            let (meta, path) = entry
                .split_once('\t')
                .ok_or_else(|| Stop::Failed(format!("git ls-tree: {entry:?}")))?;
            let mut meta = meta.split(' ');
            let (mode, kind, oid) = (meta.next(), meta.next(), meta.next());
            if kind == Some("blob") && mode != Some("120000") {
                blobs.push((oid.unwrap_or_default().to_owned(), path.to_owned()));
            }
        }
        let mut modules: BTreeMap<String, Module> = BTreeMap::new();
        for (_, path) in &blobs {
            let m = crate::module_of(path, depth);
            let e = modules.entry(m.to_owned()).or_insert_with(|| Module {
                path: m.to_owned(),
                ..Module::default()
            });
            e.files += 1;
        }
        let mut names: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for m in modules.keys() {
            if let Some(n) = crate::name_of(m) {
                names.entry(n).or_default().push(m.clone());
            }
        }
        let mut readers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        self.each_blob(&blobs, |path, content| {
            let Some(lines) = crate::lines_of(content) else {
                return;
            };
            let own = crate::module_of(path, depth);
            if let Some(m) = modules.get_mut(own) {
                m.lines += lines;
            }
            for w in crate::words(content) {
                for named in names.get(&w).into_iter().flatten() {
                    if named != own {
                        readers
                            .entry(named.clone())
                            .or_default()
                            .insert(own.to_owned());
                    }
                }
            }
        })?;
        let log = self.bytes(&[
            "log",
            "--no-merges",
            "--no-renames",
            "-z",
            "--format=%x01%ct",
            "--name-only",
            &self.at.commit,
        ])?;
        let commits = crate::parse_log(&log)
            .ok_or_else(|| Stop::Failed("git log: an answer that does not read".into()))?;
        let keys: BTreeSet<String> = modules.keys().cloned().collect();
        let history = crate::history(&keys, &commits, depth, since);
        Ok(modules
            .into_values()
            .map(|mut m| {
                if let Some((last, recent)) = history.get(&m.path) {
                    m.last_commit = *last;
                    m.recent_commits = *recent;
                }
                m.referenced_by = readers.get(&m.path).map_or(0, |r| r.len() as u32);
                m
            })
            .collect())
    }

    /// The tree id of `module`'s directory at the commit read: the whole
    /// tree for [`crate::ROOT`]. None when no directory has that path.
    pub fn tree(&self, module: &str) -> Result<Option<String>, Stop> {
        if module == crate::ROOT {
            let rev = format!("{}^{{tree}}", self.at.commit);
            let out = self.bytes(&["rev-parse", "--verify", "--quiet", &rev])?;
            return Ok(Some(String::from_utf8_lossy(&out).trim().to_owned()));
        }
        if !crate::sent::is_module_path(module) {
            return Ok(None);
        }
        let out = self.bytes(&[
            "ls-tree",
            "-z",
            "--full-tree",
            &self.at.commit,
            "--",
            module,
        ])?;
        // One entry, "<mode> <type> <oid>\t<path>", or none.
        for entry in out.split(|&b| b == 0).filter(|e| !e.is_empty()) {
            let entry = String::from_utf8_lossy(entry);
            let Some((meta, path)) = entry.split_once('\t') else {
                return Err(Stop::Failed(format!("git ls-tree: {entry:?}")));
            };
            let mut meta = meta.split(' ');
            let (kind, oid) = (meta.nth(1), meta.next());
            if path == module && kind == Some("tree") {
                return Ok(oid.map(str::to_owned));
            }
        }
        Ok(None)
    }

    /// `f(path, content)` for each blob, read through one `git cat-file
    /// --batch`.
    fn each_blob(
        &self,
        blobs: &[(String, String)],
        mut f: impl FnMut(&str, &[u8]),
    ) -> Result<(), Stop> {
        let failed = |e: std::io::Error| Stop::Failed(format!("git cat-file: {e}"));
        let mut child = self
            .command(&["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        let mut stdin = child.stdin.take().expect("piped");
        let oids: String = blobs.iter().map(|(oid, _)| format!("{oid}\n")).collect();
        // Written from its own thread: git answers while it reads, and a
        // pipe that fills both ways would hold both of us.
        let writer = std::thread::spawn(move || stdin.write_all(oids.as_bytes()));
        let mut out = BufReader::new(child.stdout.take().expect("piped"));
        let mut header = String::new();
        let mut content = Vec::new();
        for (oid, path) in blobs {
            header.clear();
            out.read_line(&mut header).map_err(failed)?;
            let mut parts = header.split_whitespace();
            let (got, kind, size) = (parts.next(), parts.next(), parts.next());
            let size: usize = match (got, kind, size.and_then(|s| s.parse().ok())) {
                (Some(g), Some("blob"), Some(n)) if g == oid => n,
                _ => {
                    return Err(Stop::Failed(format!(
                        "git cat-file: {path}: {:?}",
                        header.trim()
                    )));
                }
            };
            content.clear();
            content.resize(size + 1, 0);
            out.read_exact(&mut content).map_err(failed)?;
            content.pop();
            f(path, &content);
        }
        drop(out);
        writer
            .join()
            .map_err(|_| Stop::Failed("git cat-file: the writer stopped".into()))?
            .map_err(failed)?;
        let status = child.wait().map_err(failed)?;
        if !status.success() {
            return Err(Stop::Failed(format!("git cat-file: {status}")));
        }
        Ok(())
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut rest = vec![OsStr::new("-C"), self.dir.as_os_str()];
        rest.extend(args.iter().map(OsStr::new));
        let words = argv_owners::git_with_program(OsStr::new(&self.git), &rest);
        let mut c = Command::new(words[0]);
        c.args(&words[1..]);
        // Reading takes no lock and writes no index.
        c.env("GIT_OPTIONAL_LOCKS", "0");
        c.env("GIT_TERMINAL_PROMPT", "0");
        // A module path is a path, never a pattern.
        c.env("GIT_LITERAL_PATHSPECS", "1");
        c
    }

    fn bytes(&self, args: &[&str]) -> Result<Vec<u8>, Stop> {
        self.git(args).map_err(Stop::from)
    }

    fn git(&self, args: &[&str]) -> Result<Vec<u8>, Git> {
        let name = format!("git {}", args[0]);
        let out = bounded::run(
            &name,
            &mut self.command(args),
            None,
            self.bound,
            Kill::Child,
            Out::Capture(GIT_MAX),
        )
        .map_err(|f| {
            if f.timed_out {
                Git::Hung(f.why)
            } else {
                Git::Failed(f.why)
            }
        })?;
        if !out.status.success() {
            return Err(Git::Failed(format!(
                "git {}: {}",
                args[0],
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(out.stdout)
    }

    fn text(&self, args: &[&str]) -> Result<String, Git> {
        self.git(args)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    }
}
