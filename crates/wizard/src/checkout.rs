//! A shallow checkout of a project's default branch, kept for reading.

use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tokio::process::Command;
use tokio::sync::{Mutex, RwLock, RwLockReadGuard};

use crate::{Secret, valid_repo};

const GAP: Duration = Duration::from_secs(600);
const GIT_TIMEOUT: Duration = Duration::from_secs(120);
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A refresh holds the tree just now.
#[derive(Debug, PartialEq, Eq)]
pub struct Busy;

pub struct Checkout {
    root: PathBuf,
    repo: String,
    git: String,
    remote: String,
    gap: Duration,
    /// What the environment of a child is read through: the wizard's
    /// own when this is None, a test's own view for tests. Only the
    /// names of `CHILD_ENV` are ever asked of it.
    env: Option<Arc<crate::ChildEnv<'static>>>,
    /// When the last refresh succeeded. Held across a refresh, so two
    /// callers do not run `git` on the same directory together.
    last: Mutex<Option<Instant>>,
    /// Held for writing while `git` changes the tree, for reading while the
    /// tree is read, so a reset cannot swap a file mid-read.
    tree: RwLock<()>,
}

impl Checkout {
    pub fn at(root: &Path, repo: &str) -> Checkout {
        Checkout {
            root: root.to_owned(),
            repo: repo.to_owned(),
            git: argv_owners::GIT_PROGRAM.to_owned(),
            remote: "https://github.com".to_owned(),
            gap: GAP,
            env: None,
            last: Mutex::new(None),
            tree: RwLock::new(()),
        }
    }

    /// Another `git` binary. For tests.
    pub fn with_git(mut self, git: &str) -> Checkout {
        self.git = git.to_owned();
        self
    }

    /// Another place the repository is fetched from: `<base>/<repo>.git`.
    /// For tests.
    pub fn with_remote_base(mut self, base: &str) -> Checkout {
        self.remote = base.trim_end_matches('/').to_owned();
        self
    }

    /// Another time between two refreshes. For tests.
    pub fn with_gap(mut self, gap: Duration) -> Checkout {
        self.gap = gap;
        self
    }

    /// Another view of the environment a child is given. For tests, so
    /// one can hold a planted secret-looking name without touching the
    /// process of anyone else.
    pub fn with_env(
        mut self,
        look: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) -> Checkout {
        self.env = Some(Arc::new(look));
        self
    }

    /// `read::search` on the tree, while no refresh changes it.
    pub async fn search(&self, words: &str, docs_only: bool) -> Vec<crate::read::Hit> {
        let _tree: RwLockReadGuard<()> = self.tree.read().await;
        crate::read::search(&self.root, words, docs_only)
    }

    /// `read::file` on the tree, while no refresh changes it.
    pub async fn file(
        &self,
        path: &str,
        from: u32,
        lines: u32,
    ) -> Result<String, crate::read::NotHere> {
        let _tree: RwLockReadGuard<()> = self.tree.read().await;
        crate::read::file(&self.root, path, from, lines)
    }

    /// `read::search` on the tree, or `Busy` while a refresh changes it, so
    /// a turn never waits on `git`.
    pub fn try_search(&self, words: &str, docs_only: bool) -> Result<Vec<crate::read::Hit>, Busy> {
        let _tree = self.tree.try_read().map_err(|_| Busy)?;
        Ok(crate::read::search(&self.root, words, docs_only))
    }

    /// `read::file` on the tree, or `Busy` while a refresh changes it.
    pub fn try_file(
        &self,
        path: &str,
        from: u32,
        lines: u32,
    ) -> Result<Result<String, crate::read::NotHere>, Busy> {
        let _tree = self.tree.try_read().map_err(|_| Busy)?;
        Ok(crate::read::file(&self.root, path, from, lines))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Clone, or fetch and reset to the default branch. Within ten minutes of
    /// the last good refresh it does nothing. The token reaches `git` only
    /// through `GIT_ASKPASS`: a script and a token file this call makes in a
    /// directory only this user can enter, both gone when the call ends.
    pub async fn refresh(&self, token: &Secret) -> Result<(), String> {
        if !valid_repo(&self.repo) {
            return Err("the repository name is not allowed".to_owned());
        }
        let mut last = self.last.lock().await;
        if last.is_some_and(|t| t.elapsed() < self.gap) {
            return Ok(());
        }
        // The guard removes the directory however this future ends.
        let dir = PrivateDir::make()?;
        let tree = self.tree.write().await;
        let result = self.run(dir.path(), token).await;
        drop(tree);
        result?;
        *last = Some(Instant::now());
        Ok(())
    }

    async fn run(&self, dir: &Path, token: &Secret) -> Result<(), String> {
        let askpass = write_askpass(dir, token)?;
        let url = format!("{}/{}.git", self.remote, self.repo);
        let root = self.root.to_string_lossy().into_owned();
        if self.root.join(".git").is_dir() {
            let fetched = match self
                .git(&askpass, &["-C", &root, "fetch", "--depth", "1", "origin"])
                .await
            {
                Ok(()) => {
                    self.git(&askpass, &["-C", &root, "reset", "--hard", "origin/HEAD"])
                        .await
                }
                Err(e) => Err(e),
            };
            if fetched.is_err() {
                // A tree that may be half fetched is not kept: the next
                // refresh clones it again.
                let _ = std::fs::remove_dir_all(&self.root);
            }
            return fetched;
        }
        // Cloned beside the root and moved in whole, so a clone cut off
        // half way never looks like a checkout.
        let tmp = self.staging()?;
        let _ = std::fs::remove_dir_all(&tmp);
        let staged = tmp.to_string_lossy().into_owned();
        let cloned = match self
            .git(&askpass, &["clone", "--depth", "1", &url, &staged])
            .await
        {
            Ok(()) => {
                // A root left with no `.git` holds nothing worth keeping.
                let _ = std::fs::remove_dir_all(&self.root);
                std::fs::rename(&tmp, &self.root)
                    .map_err(|_| "the new checkout could not be moved in".to_owned())
            }
            Err(e) => Err(e),
        };
        if cloned.is_err() {
            let _ = std::fs::remove_dir_all(&tmp);
        }
        cloned
    }

    /// Where a clone is made before it becomes the root: `<root>.tmp`.
    fn staging(&self) -> Result<PathBuf, String> {
        let name = self
            .root
            .file_name()
            .ok_or_else(|| "the checkout has no directory name".to_owned())?;
        let mut name = name.to_owned();
        name.push(".tmp");
        Ok(self.root.with_file_name(name))
    }

    async fn git(&self, askpass: &Path, args: &[&str]) -> Result<(), String> {
        let mut rest = vec!["-c", "credential.helper="];
        rest.extend_from_slice(args);
        let words = argv_owners::git_with_program(self.git.as_str(), &rest);
        let mut cmd = Command::new(words[0]);
        match &self.env {
            None => crate::child_env(&mut cmd),
            Some(look) => crate::child_env_by(&mut cmd, |name| look(name)),
        }
        .args(&words[1..])
        .env("GIT_ASKPASS", askpass)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
        let mut child = crate::spawn(&mut cmd, argv_owners::GIT_PROGRAM)
            .await
            .map_err(|_| "git could not be run".to_owned())?;
        let status = tokio::time::timeout(GIT_TIMEOUT, child.wait())
            .await
            .map_err(|_| "git did not finish in time".to_owned())?
            .map_err(|_| "git could not be run".to_owned())?;
        if status.success() {
            Ok(())
        } else {
            Err("git could not refresh the checkout".to_owned())
        }
    }
}

/// A new directory only this user can enter, removed when dropped.
struct PrivateDir(PathBuf);

impl PrivateDir {
    fn make() -> Result<PrivateDir, String> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let dir = std::env::temp_dir().join(format!(
            "wizard-askpass-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|_| "a private directory could not be made".to_owned())?;
        Ok(PrivateDir(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_askpass(dir: &Path, token: &Secret) -> Result<PathBuf, String> {
    use std::io::Write;
    let fail = |_| "the credential helper could not be written".to_owned();
    let file = dir.join("token");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .map_err(fail)?;
    f.write_all(token.expose().as_bytes()).map_err(fail)?;
    drop(f);
    let script = dir.join("askpass");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&script)
        .map_err(fail)?;
    // The path is ours and holds no quote, so it needs no escaping.
    let body = format!(
        "#!/bin/sh\ncase \"$1\" in\n  Username*) echo x-access-token ;;\n  *) cat '{}' ;;\nesac\n",
        file.display()
    );
    f.write_all(body.as_bytes()).map_err(fail)?;
    Ok(script)
}
