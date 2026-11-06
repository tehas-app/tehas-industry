//! A shallow checkout of a project's default branch, kept for reading.

use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tokio::process::Command;
use tokio::sync::Mutex;

use crate::{Secret, valid_repo};

const GAP: Duration = Duration::from_secs(600);
const GIT_TIMEOUT: Duration = Duration::from_secs(120);
static COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct Checkout {
    root: PathBuf,
    repo: String,
    git: String,
    remote: String,
    gap: Duration,
    /// When the last refresh succeeded. Held across a refresh, so two
    /// callers do not run `git` on the same directory together.
    last: Mutex<Option<Instant>>,
}

impl Checkout {
    pub fn at(root: &Path, repo: &str) -> Checkout {
        Checkout {
            root: root.to_owned(),
            repo: repo.to_owned(),
            git: "git".to_owned(),
            remote: "https://github.com".to_owned(),
            gap: GAP,
            last: Mutex::new(None),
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
        let dir = private_dir()?;
        let result = self.run(&dir, token).await;
        let _ = std::fs::remove_dir_all(&dir);
        result?;
        *last = Some(Instant::now());
        Ok(())
    }

    async fn run(&self, dir: &Path, token: &Secret) -> Result<(), String> {
        let askpass = write_askpass(dir, token)?;
        let url = format!("{}/{}.git", self.remote, self.repo);
        let root = self.root.to_string_lossy().into_owned();
        if self.root.join(".git").is_dir() {
            self.git(&askpass, &["-C", &root, "fetch", "--depth", "1", "origin"])
                .await?;
            self.git(&askpass, &["-C", &root, "reset", "--hard", "origin/HEAD"])
                .await
        } else {
            self.git(&askpass, &["clone", "--depth", "1", &url, &root])
                .await
        }
    }

    async fn git(&self, askpass: &Path, args: &[&str]) -> Result<(), String> {
        let mut cmd = Command::new(&self.git);
        cmd.args(["-c", "credential.helper="])
            .args(args)
            .env("GIT_ASKPASS", askpass)
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let status = tokio::time::timeout(GIT_TIMEOUT, cmd.status())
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

/// A new directory only this user can enter. It must not exist yet.
fn private_dir() -> Result<PathBuf, String> {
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
    Ok(dir)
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
    f.write_all(token.text().as_bytes()).map_err(fail)?;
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
