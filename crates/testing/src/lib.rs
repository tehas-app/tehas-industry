//! What the crates' tests share: the helper that writes a script and then
//! runs it, a scratch directory that removes itself, a free port, a fake
//! host that answers command lines and records them, and the runner of the
//! `*.test.html` pages in a headless browser. With
//! the `fakes` feature, the fake servers too: GitHub, a factory's MCP server
//! and a plain server that answers each path what the test gives it. One of
//! each, so a test of any crate stands GitHub in the same way.
//!
//! A test that writes an executable and runs it at once can fail with
//! `ETXTBSY` (`Text file busy`). Cargo runs a crate's tests as threads of one
//! process, and any thread that forks between the write and the exec leaves
//! the script open for writing in the child, which keeps the kernel from
//! exec-ing it. It shows on a loaded host, where forks land in the gap, and
//! not on an idle runner, so it reads as a flake.
//!
//! Here the file is only ever open for writing inside the `install` child, so
//! no fork of the test process can hold it.

pub mod browser;
#[cfg(feature = "fakes")]
pub mod fake_github;
pub mod fake_host;
#[cfg(feature = "fakes")]
pub mod fake_http;
#[cfg(feature = "fakes")]
pub mod fake_mcp;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// A fresh, empty directory under the system temp dir, removed with all it
/// holds when the value drops, so a test leaves nothing behind whether it
/// passes or panics. Runners keep their `/tmp` for weeks: a directory that
/// outlives its test piles up until the disk or its inodes run out.
///
/// It dereferences to its `Path`, so `dir.join("x")` and `&dir` where a
/// `&Path` is wanted both work, and it passes as a command's argument or
/// environment value. Keep the value alive for as long as the test
/// uses the directory: `let _dir = ...`, never `let _ = ...`.
pub struct TestDir(PathBuf);

impl TestDir {
    /// `<temp>/<prefix>-<pid>-<n>`, made empty. `n` counts the directories
    /// this process has made, since every test of a crate shares one process
    /// id. A runner reuses process ids, so one an earlier run left under the
    /// same name goes first.
    pub fn new(prefix: &str) -> TestDir {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("{prefix}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("TestDir: cannot make the directory");
        TestDir(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl std::ops::Deref for TestDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<std::ffi::OsStr> for TestDir {
    fn as_ref(&self) -> &std::ffi::OsStr {
        self.0.as_os_str()
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A port on 127.0.0.1 that was free a moment ago, for a program under test
/// to listen on. Another process can take it before the program binds it, so
/// a test that starts a server on it retries on a new port when the start
/// fails.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .expect("free_port: cannot bind 127.0.0.1:0")
        .port()
}

/// `body` at `path`, mode 0755, ready to run.
///
/// The body goes to a private temporary file beside `path`, `install` puts it
/// in place with the mode set, and the temporary file is removed. `path`
/// itself is never opened for writing by this process, so a thread forking
/// elsewhere in the test binary cannot hold it open and fail the exec.
pub fn write_exe(path: &Path, body: &str) {
    let dir = path.parent().expect("write_exe: a path in a directory");
    std::fs::create_dir_all(dir).expect("write_exe: cannot make the directory");

    let staged = staging_path(path);
    write_private(&staged, body);
    // The child opens `path` for writing; nothing of ours ever does.
    let placed = install(&staged, path);
    // The temporary file goes whether the copy came off or not.
    let _ = std::fs::remove_file(&staged);
    placed.expect("write_exe: cannot put the script in place");
}

/// The temporary file of `path`: beside it and named for it, so a call
/// staging one target never touches another's. The clock says which call made
/// it, since every test of a crate shares one process id.
fn staging_path(path: &Path) -> std::path::PathBuf {
    use std::time::{SystemTime, UNIX_EPOCH};

    let name = path
        .file_name()
        .expect("write_exe: a path with a file name");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("write_exe: the clock is before the epoch")
        .as_nanos();
    let mut staged = std::ffi::OsString::from(name);
    staged.push(format!(".staged.{}-{}", std::process::id(), nanos));
    path.parent().unwrap().join(staged)
}

/// The body at `path`, private to this account: `install` reads it as us, so
/// nothing wider is needed, and a body may hold a secret.
fn write_private(path: &Path, body: &str) {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .expect("write_exe: cannot open the temporary file");
    file.write_all(body.as_bytes())
        .expect("write_exe: cannot write the temporary file");
    file.flush()
        .expect("write_exe: cannot flush the temporary file");
}

/// Put `staged` at `path` with mode 0755 in a child process, which is the
/// only writer `path` ever has.
fn install(staged: &Path, path: &Path) -> Result<(), String> {
    let out = Command::new("install")
        .args(["-m", "0755", "--"])
        .arg(staged)
        .arg(path)
        .output()
        .map_err(|e| format!("install {}: {e}", path.display()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "install {}: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Takes a lock the test has just let go: calls `take` until it succeeds,
/// for at most five seconds, and returns its last answer. An `flock` the
/// test drops is not free at once when another test of the same process
/// forks in that moment: the child holds a copy of the open file until it
/// execs. Use it only where the test released the lock itself.
pub fn take_released<T, E>(mut take: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let got = take();
        if got.is_ok() || std::time::Instant::now() >= deadline {
            return got;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
