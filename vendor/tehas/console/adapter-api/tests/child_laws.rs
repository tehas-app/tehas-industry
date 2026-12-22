//! The laws of the caller's starter (design DS4 3.2, tehas-factory
//! #5200): a child is ready before a bound runs, a child that says
//! nothing is down, a child that says another thing is down, and
//! dropping the child takes the child and its directory away.
//!
//! The laws drive the real starter against stub programs the law
//! writes: the starter execs the path it is given with an empty
//! environment but the four names it gives, so the stubs are scripts
//! that answer with exactly the one line a child owes and serve until
//! their stdin ends, as the child does. The site's preflight over the
//! child's folder, and the one hand of the peer, are in `src/child.rs`
//! beside the starter; the child's own answering is in the adapter's
//! `src/child_tests.rs`.

use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tehas_adapter_api::child::Child;
use tehas_adapter_api::sockets::Socket;
use tehas_ports::RepoName;

static NEXT: AtomicU32 = AtomicU32::new(0);

/// The folder of a law: it removes the folder when the value drops, as
/// `TestDir` of tehas-core does, so a law that stops early takes it too.
struct Law {
    path: PathBuf,
}

impl std::ops::Deref for Law {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl Drop for Law {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// A short temporary directory of a law, 700, removed when it lets go.
fn temp() -> Law {
    let root = if std::env::temp_dir().as_os_str().len() + 40 < 107 {
        std::env::temp_dir()
    } else {
        PathBuf::from("/tmp")
    };
    let path = root.join(format!(
        "cl-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&path)
        .expect("a directory");
    Law { path }
}

fn repo(text: &str) -> RepoName {
    RepoName::new(text).expect("a repository name")
}

/// The stub child the law writes: the starter execs it with `--child`,
/// its socket and its one `--for`, in the empty environment of the four
/// names it gives. The body says what a child says, or does not.
fn stub(dir: &Path, body: &str) -> PathBuf {
    let path = dir.join("tehas-adapter");
    use std::io::Write;
    let mut file = fs::File::create(&path).expect("the stub opens");
    file.write_all(format!("#!/bin/sh\n{body}\n").as_bytes())
        .expect("the stub is written");
    // The bulk volume can hold an exec of a script it is still writing
    // out ("Text file busy"); settling the write before the law execs
    // it keeps the law about the child, not about the volume.
    file.sync_all().expect("the stub settles");
    drop(file);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("the stub runs");
    path
}

/// The ready line comes before any bound can run: the starter waits on
/// it, and the directory of the child's sockets is only in it, so no
/// bound of the caller's can reach the child before its one line.
#[test]
fn a_child_is_ready_before_a_bound_runs() {
    let dir = temp();
    let work = dir.join("work");
    let go = dir.join("go");
    let program = stub(
        &dir,
        &format!(
            "i=0\nwhile [ ! -e '{}' ]; do i=$((i+1)); if [ $i -gt 600 ]; then exit 1; fi; sleep 0.05; done\nmkdir -p '{w}/a/b'\necho \"ready {w}\"\ncat >/dev/null || true\n",
            go.display(),
            w = work.display()
        ),
    );
    let (tx, rx) = mpsc::channel();
    let started = std::time::Instant::now();
    thread::spawn(move || tx.send(Child::start(&program, Socket::Console, &repo("a/b"), None)));
    assert!(
        rx.recv_timeout(Duration::from_millis(400)).is_err(),
        "the starter waits on the ready line: the child that says nothing yet holds the caller back, so nothing of the caller can be bound yet either"
    );
    assert!(started.elapsed() >= Duration::from_millis(300));
    fs::write(&go, b"").expect("the marker lets the child speak");
    let child = rx
        .recv_timeout(Duration::from_secs(30))
        .expect("the child answered")
        .expect("the one ready line read");
    assert_eq!(child.dir(), work);
}

/// A child that says nothing is down: the caller gets the `Down` it
/// answers with before any write, not a hung command.
#[test]
fn a_child_that_says_nothing_is_down() {
    let dir = temp();
    let program = stub(&dir, "exit 0");
    let why = Child::start(&program, Socket::Console, &repo("a/b"), None)
        .expect_err("a silent child is down");
    assert!(why.why.contains("said"), "{why:?}");
}

/// A child that says another thing than its ready line is down too:
/// its words reach the caller, and the command stops.
#[test]
fn a_child_that_says_another_thing_is_down() {
    let dir = temp();
    let program = stub(&dir, "echo hello there\nexit 0");
    let why = Child::start(&program, Socket::Console, &repo("a/b"), None)
        .expect_err("a child that rambles is down");
    assert!(why.why.contains("hello"), "{why:?}");
    assert!(why.why.contains("ready"), "{why:?}");
}

/// Dropping the child removes its directory: the caller held the pipe
/// the child served until, the child ends with it and takes its directory
/// away as the real one does, and nothing of the child is left standing.
#[test]
fn dropping_the_child_removes_its_directory() {
    let dir = temp();
    let work = dir.join("work");
    let program = stub(
        &dir,
        &format!(
            "mkdir -p '{w}/a/b'\necho \"ready {w}\"\ncat >/dev/null || true\nrm -rf '{w}'\n",
            w = work.display()
        ),
    );
    let child =
        Child::start(&program, Socket::Console, &repo("a/b"), None).expect("the child said ready");
    assert!(child.dir().exists(), "the child stands in its directory");
    drop(child);
    assert!(
        !work.exists(),
        "dropping the child removed {} with it",
        work.display()
    );
}

/// A program that is not there is down at once: the busy window is
/// spent only on a program the volume holds, and the caller answers
/// with the `Down` of a child that does not start.
#[test]
fn a_program_that_is_no_program_is_down() {
    let dir = temp();
    let program = dir.join("no-such-program");
    let why = Child::start(&program, Socket::Console, &repo("a/b"), None)
        .expect_err("no program is down");
    assert!(why.why.contains("does not start"), "{why:?}");
}

/// A fresh program the volume still holds busy for a moment starts
/// within the window: the starter asks again and the child says its
/// one line. Where the volume never holds a fresh write busy, the
/// first ask stands and the law says the same.
#[test]
fn a_child_busy_for_a_moment_starts_within_the_window() {
    let dir = temp();
    let work = dir.join("work");
    let program = stub(
        &dir,
        &format!(
            "mkdir -p '{w}/a/b'\necho \"ready {w}\"\ncat >/dev/null || true\n",
            w = work.display()
        ),
    );
    // A writer holds the file busy for a moment, as the volume does
    // when it has not caught up with a fresh script.
    let held = fs::OpenOptions::new()
        .append(true)
        .open(&program)
        .expect("the stub stays open to its writer");
    let keeper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        drop(held);
    });
    let child =
        Child::start(&program, Socket::Console, &repo("a/b"), None).expect("the child said ready");
    keeper.join().expect("the writer let go");
    assert!(child.dir().exists(), "the busy child stands");
    drop(child);
}

/// The child that rambles instead of its ready line is ended too: the
/// caller holds no child it did not accept, and nothing of the child
/// is left standing behind the refusal.
#[test]
fn the_child_that_rambles_is_ended_as_it_is_refused() {
    let dir = temp();
    let program = stub(
        &dir,
        &format!(
            "echo $$ > '{d}/pid'\necho hello there\nwhile :; do sleep 0.05; done\n",
            d = dir.display()
        ),
    );
    let why = Child::start(&program, Socket::Console, &repo("a/b"), None)
        .expect_err("a child that rambles is down");
    assert!(why.why.contains("hello"), "{why:?}");
    let pid_file = dir.join("pid");
    let pid = loop {
        let text = fs::read_to_string(&pid_file).unwrap_or_default();
        if !text.trim().is_empty() {
            break text.trim().to_string();
        }
        thread::sleep(Duration::from_millis(20));
    };
    let stood = PathBuf::from(format!("/proc/{pid}"));
    let started = std::time::Instant::now();
    while stood.exists() && started.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(50));
    }
    assert!(
        !stood.exists(),
        "the refused child was ended, not left standing"
    );
}

/// The starter hands the program the empty environment of the four
/// names it gives: a proxy of the caller's, and any setting of the
/// service's names, never reach the child, as the unit clears them
/// (DS4 3.2). The stub says the one ready line and records what it
/// stands in; the law reads the record.
#[test]
fn the_child_is_started_with_the_four_names_alone() {
    let dir = temp();
    let work = dir.join("work");
    let program = stub(
        &dir,
        &format!(
            "mkdir -p '{w}/a/b'\nif [ -n \"${{PROXY:-}}\" ]; then echo proxy >> '{w}/leak'; fi\nif [ -n \"${{TEHAS_ADAPTER_SOCK_DIR:-}}\" ]; then echo setting >> '{w}/leak'; fi\necho \"ready {w}\"\ncat >/dev/null || true\n",
            w = work.display()
        ),
    );
    // The caller's own environment carries a proxy and a service
    // setting: neither may reach the child.
    std::env::set_var("PROXY", "http://leak.example");
    std::env::set_var("TEHAS_ADAPTER_SOCK_DIR", "/leak");
    let child =
        Child::start(&program, Socket::Console, &repo("a/b"), None).expect("the child said ready");
    std::env::remove_var("PROXY");
    std::env::remove_var("TEHAS_ADAPTER_SOCK_DIR");
    let leak = work.join("leak");
    let seen = fs::read_to_string(&leak).unwrap_or_default();
    assert!(
        seen.is_empty(),
        "the child stands in {seen:?}: the starter gives only the four names"
    );
    drop(child);
}

/// What passes the starter's cleared environment into the child is this
/// list and nothing else: the four names a program of the host reads,
/// and the live run's word naming the record of served calls. The
/// caller holds all five and one name more; the stub writes the names
/// its own process was started with.
#[test]
fn what_passes_into_the_child_is_the_list_alone() {
    let dir = temp();
    let work = dir.join("work");
    let program = stub(
        &dir,
        &format!(
            "mkdir -p '{w}/a/b'\ntr '\\0' '\\n' </proc/$$/environ | sed 's/=.*//' | sort >'{w}/names'\necho \"ready {w}\"\ncat >/dev/null || true\n",
            w = work.display()
        ),
    );
    if std::env::var_os("TMPDIR").is_none() {
        std::env::set_var("TMPDIR", std::env::temp_dir());
    }
    if std::env::var_os("XDG_RUNTIME_DIR").is_none() {
        std::env::set_var("XDG_RUNTIME_DIR", &*dir);
    }
    std::env::set_var("TEHAS_LIVE_CALLS", dir.join("calls.tsv"));
    std::env::set_var("TEHAS_LAW_NOT_PASSED", "1");
    let child =
        Child::start(&program, Socket::Console, &repo("a/b"), None).expect("the child said ready");
    std::env::remove_var("TEHAS_LAW_NOT_PASSED");
    std::env::remove_var("TEHAS_LIVE_CALLS");
    let names = fs::read_to_string(work.join("names")).expect("the stub wrote its names");
    let names: Vec<&str> = names.lines().collect();
    assert_eq!(
        names,
        [
            "HOME",
            "PATH",
            "TEHAS_LIVE_CALLS",
            "TMPDIR",
            "XDG_RUNTIME_DIR"
        ]
    );
    drop(child);
}
