//! What the crates' tests share: the helper that writes a script and then
//! runs it, a scratch directory that removes itself, a free port, a fake
//! host that answers command lines and records them, and the runner of the
//! `*.test.html` pages in a headless browser and of the page scripts' Node
//! tests, and the reading of a directory's files for a pure crate. With
//! the `fakes` feature, the fake servers too: a factory's MCP server and a
//! plain server that answers each path what the test gives it. One of each,
//! so a test of any crate stands them in the same way. The fake GitHub is
//! the adapter's own, `github_client::fake` behind its `fake` feature (I4
//! slice 23); the host's commands meet tehas's fake site over a `World`
//! instead (I4 slice 22c).
//! With the `schema` feature, a check of JSON against the schemas in
//! `api/`.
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
pub mod fake_host;
#[cfg(feature = "fakes")]
pub mod fake_http;
#[cfg(feature = "fakes")]
pub mod fake_mcp;
mod keep_rules;
pub mod node;
#[cfg(feature = "schema")]
mod schema;
#[cfg(feature = "schema")]
pub use schema::check;

pub use keep_rules::{Keeper, keeps_as_the_store_does};

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// A mark no other test's process carries: `test.<what>.<pid>.<n>`, `n`
/// counting the marks this process has made. Tests put it in the
/// environment of the processes they start, to find or kill those alone.
pub fn unique_mark(what: &str) -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!(
        "test.{what}.{}.{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    )
}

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

/// The settings' listener certificate: the PEM the settings' adapter
/// tests give the gateway's adapter listener as `adapter_cert`. It names
/// `gw.example.org` exactly, the name the example's listener carries.
const LISTENER_CERT: &[u8] =
    include_bytes!("../../settings/tests/fixtures/adapter-upstream/current.pem");

/// The example settings copied into `repo` with a listener certificate the
/// load can read: a copy that takes the adapter upstream names the listener
/// at `/etc/industry/adapter/cert.pem`, where no test host has a file, so
/// the copy carries [`LISTENER_CERT`] beside the settings and names it.
/// `set` is the settings' own edit of the line, `settings::adapter_cert_set`
/// at each caller: this crate writes the PEM and asks the caller's edit to
/// name it. The shipped example asks for nothing (tehas-app/tehas-industry#2834):
/// it leaves the listener's lines and the factory's client pair commented,
/// so the copy puts back what the example leaves out ([`ask_for_the_path`])
/// and the laws here run the path on a settings tree that asked. Nothing
/// else of the copied tree is touched: the settings are read as the example
/// ships them.
pub fn give_example_listener_cert(
    repo: &Path,
    set: impl FnOnce(&Path, &Path) -> Result<PathBuf, String>,
) {
    let cert = repo.join("adapter-cert.pem");
    std::fs::write(&cert, LISTENER_CERT).expect("listener certificate: cannot write the PEM");
    ask_for_the_path(repo);
    // The caller brings the settings' edit: the settings own the name of
    // their file and the write, and this crate names no crate of the
    // workspace. The edit sets the line the copy holds to the path of
    // the certificate written beside the copy. A copy that still names no
    // listener certificate is refused there, by its own words.
    set(repo, &cert).expect("listener certificate: cannot set the line");
}

/// The copy asks for the adapter upstream: the lines the shipped example
/// leaves commented come back plain, the gateway's listener lines in
/// `industry.toml` and acme-web's client pair in its `factory.toml`. A key
/// the example holds in neither form stays missing, to be refused by the
/// settings' own words.
fn ask_for_the_path(repo: &Path) {
    for (file, keys) in [
        (
            "industry.toml",
            [
                "adapter_listen",
                "adapter_name",
                "adapter_cert",
                "adapter_cert_key",
            ]
            .as_slice(),
        ),
        (
            "factories/acme-web/factory.toml",
            ["adapter_client_cert", "adapter_client_key"].as_slice(),
        ),
    ] {
        let path = repo.join(file);
        let text =
            std::fs::read_to_string(&path).expect("listener certificate: cannot read the copy");
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let bare = line.trim_start().strip_prefix('#').map(str::trim_start);
            match bare {
                Some(b) if keys.iter().any(|k| b.starts_with(&format!("{k} ="))) => {
                    let at = line.find(b).expect("the plain text stands in its own line");
                    out.push_str(&line[at..]);
                }
                _ => out.push_str(line),
            }
        }
        std::fs::write(&path, &out).expect("listener certificate: cannot write the copy");
    }
}

/// The whole example tree copied into `repo`, which must not exist, with a
/// readable listener certificate ([`give_example_listener_cert`], whose
/// `set` argument this passes on). A loaded `Settings` names the files of
/// the copy, so keep its folder alive as long as the loaded value is used.
pub fn copy_example(
    example: &Path,
    repo: &Path,
    set: impl FnOnce(&Path, &Path) -> Result<PathBuf, String>,
) {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).expect("copy_example: cannot make a folder");
        for e in std::fs::read_dir(from).expect("copy_example: cannot read a folder") {
            let e = e.expect("copy_example: one entry");
            let t = to.join(e.file_name());
            if e.file_type().expect("copy_example: one file type").is_dir() {
                copy(&e.path(), &t);
            } else {
                std::fs::copy(e.path(), &t).expect("copy_example: cannot copy a file");
            }
        }
    }
    copy(example, repo);
    give_example_listener_cert(repo, set);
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
