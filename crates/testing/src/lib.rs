//! What the crates' tests share: the helper that writes a script and then
//! runs it, a scratch directory that removes itself, a held port, a fake
//! host that answers command lines and records them, and the runner of the
//! scripts' Node tests, the check that a reading takes time near a line's length, the way to a
//! real Caddy, and the reading of a directory's files for a pure
//! crate. With
//! the `fakes` feature, the fake servers too: a factory's MCP server and a
//! plain server that answers each path what the test gives it, a paused
//! clock that stands while real sockets are at work, and what stands round a
//! workshop on a host ([`Units`]). One of each,
//! so a test of any crate stands them in the same way. The fake GitHub is
//! the adapter's own, `github_client::fake` behind its `fake` feature (I4
//! slice 23); the host's commands meet tehas's fake site over a `World`
//! instead (I4 slice 22c).
//! With the `read` feature, a factory's read interface over TLS too.
//! With the `read-commands` feature, the commands that such a factory has for it.
//! With the `read-scenes` feature, the table that holds those commands to the factory's.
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

mod caddy;
mod calls;
#[cfg(feature = "fakes")]
mod clock;
pub mod fake_host;
#[cfg(feature = "fakes")]
pub mod fake_http;
#[cfg(feature = "fakes")]
pub mod fake_mcp;
#[cfg(feature = "read")]
mod fake_read;
mod keep_rules;
mod linear;
pub mod node;
#[cfg(feature = "fakes")]
mod port;
#[cfg(feature = "read-commands")]
mod read_commands;
#[cfg(feature = "read-scenes")]
mod read_scenes;
#[cfg(feature = "schema")]
mod schema;
#[cfg(feature = "fakes")]
mod units;
#[cfg(feature = "read")]
pub use fake_read::{FakeRead, ReadScript, ReadSeen};
#[cfg(feature = "fakes")]
pub use port::{Door, Port};
#[cfg(feature = "read-commands")]
pub use read_commands::{ReadCert, ReadCommands, ReadStart, read_key};
#[cfg(feature = "read-scenes")]
pub use read_scenes::{
    READ_COMMANDS, READ_STATES, ReadScene, ReadSeenScene, read_changes, read_commit, read_played,
    read_scene, read_scenes, read_signs, read_stand_in, read_table, read_table_lacks, read_then,
    read_unfit,
};
#[cfg(feature = "schema")]
pub use schema::check;

pub use caddy::{CADDY_REQUIRED, RealCaddy, real_caddy};
pub use calls::calls_answered;
#[cfg(feature = "fakes")]
pub use clock::standing;
pub use keep_rules::{Keeper, keeps_as_the_store_does};
pub use linear::near_linear;
#[cfg(feature = "fakes")]
pub use units::{
    ANSWERS, AS_ROOT, Sockets, Units, WITHIN, lacks_sandbox, own_address, sandboxed, signal,
    until_said,
};

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// Runs the test `name` of this binary once more, in a process of its own that may
/// open `files` files, and says false when it passed there. In that process it says
/// true, and the test goes on. So the lower limit meets no other test, also where
/// all run in one process.
pub fn again_with_files(files: usize, name: &str) -> bool {
    const CHILD: &str = "TESTING_AGAIN_WITH_FILES";
    if std::env::var_os(CHILD).is_some_and(|n| n == name) {
        return true;
    }
    let out = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("ulimit -Sn {files} && exec \"$0\" \"$@\""))
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, name)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && said.contains("1 passed"),
        "{}: {said}{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    false
}

/// Lets this process open `files` files at least, for a test with many
/// connections in a shell that allows fewer. The limit is never lowered.
pub fn needs_files(files: usize) {
    let limits = std::fs::read_to_string("/proc/self/limits").unwrap();
    let line = limits
        .lines()
        .find_map(|l| l.strip_prefix("Max open files"));
    let has = line.and_then(|l| l.split_whitespace().next()).unwrap();
    if has.parse().is_ok_and(|has: usize| has < files) {
        let me = std::process::id().to_string();
        let set = ["--pid", &me, &format!("--nofile={files}:")];
        let set = Command::new("prlimit").args(set).status();
        assert!(set.unwrap().success(), "this test needs {files} open files");
    }
}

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

/// A process that the test started can write once more while the directory goes. The
/// removal ends at a file that came behind it then, so it is begun again for a while.
impl Drop for TestDir {
    fn drop(&mut self) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while let Err(e) = std::fs::remove_dir_all(&self.0)
            && e.kind() == std::io::ErrorKind::DirectoryNotEmpty
            && std::time::Instant::now() < until
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

thread_local! {
    /// The directories [`keep`] was given on this thread.
    static KEPT: RefCell<Vec<TestDir>> = const { RefCell::new(Vec::new()) };
}

/// Keeps `dir` until this thread ends, and removes it then: for a helper that
/// gives a test something that names files of `dir`, such as loaded settings,
/// and not `dir` itself. Each test has a thread of its own, so the directory
/// lives as long as the test that asked for it, whether that passes or panics.
/// Call it on the test's own thread, not on one the test starts. Never
/// `std::mem::forget` a `TestDir`: nothing removes it then.
pub fn keep(dir: TestDir) {
    KEPT.with_borrow_mut(|kept| kept.push(dir));
}

/// Runs the test `name` of this program again in a process of its own, whose
/// umask is `mask`, and says whether this is that run, which goes on with the
/// test. A umask is the whole process's, so no test changes it beside others.
pub fn under_umask(mask: &str, name: &str) -> bool {
    const UNDER: &str = "TESTING_UNDER_UMASK";
    let this = format!("{mask} {name}");
    if std::env::var(UNDER).is_ok_and(|run| run == this) {
        return true;
    }
    let out = Command::new("sh")
        .args(["-c", "umask \"$1\" && shift && exec \"$@\"", "sh", mask])
        .arg(std::env::current_exe().expect("this test"))
        .args(["--exact", name, "--nocapture"])
        .env(UNDER, this)
        .output()
        .expect("sh runs");
    let said = [out.stdout, out.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("1 passed"), "no test {name}: {said}");
    false
}

/// A group of the user running this test beside `mine`: a file can be given to
/// it without root. `None` on GitHub's runners alone, whose user is in one
/// group: the test that asks then stops, and counts as not run.
pub fn second_group(mine: u32) -> Option<u32> {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let groups = status.lines().find_map(|l| l.strip_prefix("Groups:"));
    let on_github = std::env::var("GITHUB_ACTIONS").is_ok_and(|v| v == "true");
    group_beside(mine, groups.unwrap_or_default(), on_github)
}

/// The first of `groups` that is not `mine`. A user in no second group is a
/// failure, not a skip, as a tool that is not there is one to
/// `scripts/verify.sh`; `on_github` it is a skip, which is printed.
pub fn group_beside(mine: u32, groups: &str, on_github: bool) -> Option<u32> {
    let mut groups = groups.split_whitespace().map(|g| g.parse().unwrap());
    let second = groups.find(|g| *g != mine);
    if second.is_none() {
        let why = "the user running this test has to be in a second group: see `id -G`";
        assert!(on_github, "{why}");
        eprintln!("skipped: {why}");
    }
    second
}

/// The settings' listener certificate: the PEM the settings' adapter
/// tests give the gateway's adapter listener as `adapter_cert`. It names
/// `gw.example.org` exactly, the name the example's listener carries.
const LISTENER_CERT: &[u8] =
    include_bytes!("../../settings/tests/fixtures/adapter-upstream/current.pem");

/// The example settings copied into `repo` with a listener certificate the
/// load can read: the example names the gateway's adapter listener at
/// `/etc/industry/adapter/cert.pem`, where no test host has a file, so
/// the copy carries [`LISTENER_CERT`] beside the settings and names it.
/// `set` is the settings' own edit of the line, `settings::adapter_cert_set`
/// at each caller: this crate writes the PEM and asks the caller's edit to
/// name it. That edit serves the copy as a tree trying the adapter upstream:
/// it first brings back the commented ask lines the shipped example leaves
/// out (tehas-app/tehas-industry#2834). Nothing else of the copied tree is
/// touched: the settings are read as the example ships them.
pub fn give_example_listener_cert(
    repo: &Path,
    set: impl FnOnce(&Path, &Path) -> Result<PathBuf, String>,
) {
    let cert = repo.join("adapter-cert.pem");
    std::fs::write(&cert, LISTENER_CERT).expect("listener certificate: cannot write the PEM");
    // The caller brings the settings' edit: the settings own the name of
    // their file and the write, and this crate names no crate of the
    // workspace. The edit first brings back the commented adapter ask
    // lines of the copy, then sets the line the copy holds to the path of
    // the certificate written beside it. A copy that still names no
    // listener certificate is refused there, by its own words.
    set(repo, &cert).expect("listener certificate: cannot set the line");
}

/// The folder `from` with all in it, copied to `to`.
pub fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("copy_tree: cannot make a folder");
    for e in std::fs::read_dir(from).expect("copy_tree: cannot read a folder") {
        let e = e.expect("copy_tree: one entry");
        let t = to.join(e.file_name());
        if e.file_type().expect("copy_tree: one file type").is_dir() {
            copy_tree(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), &t).expect("copy_tree: cannot copy a file");
        }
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
    copy_tree(example, repo);
    give_example_listener_cert(repo, set);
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

/// A terminal of the test's own: the end it reads what is shown from, and the
/// end a program writes to. With the first dropped the terminal is gone, and
/// each write to it fails, as after an ssh connection that closed.
pub fn terminal() -> (std::fs::File, std::fs::File) {
    let made = nix::pty::openpty(None, None).expect("a terminal");
    for end in [&made.master, &made.slave] {
        let on_exec = nix::fcntl::FcntlArg::F_SETFD(nix::fcntl::FdFlag::FD_CLOEXEC);
        nix::fcntl::fcntl(end, on_exec).expect("closed in the programs of a test");
    }
    (made.master.into(), made.slave.into())
}
