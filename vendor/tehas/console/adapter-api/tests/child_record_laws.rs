//! The record of served calls of a child host: a child the starter starts
//! writes its served calls where the service writes its own, so the
//! release read of `tehasbot status` leaves its line in the live run's
//! record. A program of its own, since the record is named by a word of
//! the environment.
//!
//! The starter execs a stub that serves the ports' fakes through the
//! test program `serve_fake`, on the real serving path, in the folder a
//! child binds, and says the ready line a child owes. The stub puts up
//! no fence; the law of a fenced child is tehas-adapter's own, in
//! `src/child_tests.rs`.

use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

use tehas_adapter_api::child::{socket_folder, Child};
use tehas_adapter_api::record::LIVE_CALLS;
use tehas_adapter_api::sockets::Socket;
use tehas_ports::{Actor, Caller, RepoName, Site as _};

/// A short directory of the law, 700, under a root whose socket paths fit.
fn temp() -> PathBuf {
    let root = if std::env::temp_dir().as_os_str().len() + 40 < 107 {
        std::env::temp_dir()
    } else {
        PathBuf::from("/tmp")
    };
    let path = root.join(format!("crl-{}", std::process::id()));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&path)
        .expect("a directory");
    path
}

/// The stub child: it binds the fake's sockets in the folder of `repo`,
/// says ready once the console socket stands, and serves until the
/// starter closes its stdin.
fn stub(dir: &Path, repo: &RepoName) -> PathBuf {
    let work = dir.join("w");
    let folder = work.join(socket_folder(repo));
    fs::write(dir.join("world.json"), "{}").expect("the world is written");
    let body = format!(
        "#!/bin/sh\nmkdir -p -m 700 '{f}'\nexec 3<&0\n'{fake}' '{world}' '{f}' <&3 &\ni=0\nwhile [ ! -S '{f}/{sock}' ]; do i=$((i+1)); if [ $i -gt 600 ]; then exit 1; fi; sleep 0.05; done\necho \"ready {w}\"\nwait\n",
        f = folder.display(),
        fake = env!("CARGO_BIN_EXE_serve_fake"),
        world = dir.join("world.json").display(),
        sock = Socket::Console.name(),
        w = work.display(),
    );
    let path = dir.join("tehas-adapter");
    fs::write(&path, body).expect("the stub is written");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("the stub runs");
    path
}

/// A served code-host.recent-releases of a child leaves exactly one line
/// in the record the caller names, of the six words the service writes:
/// time, port, method, socket, outcome and requests.
#[test]
fn a_childs_served_recent_releases_leaves_one_record_line() {
    let dir = temp();
    let record = dir.join("calls.tsv");
    std::env::set_var(LIVE_CALLS, &record);
    let repo = RepoName::new("acme/tehas").expect("a repository name");
    let program = stub(&dir, &repo);
    let child = Child::start(&program, Socket::Console, &repo, None).expect("the child said ready");
    let site = child.site(Ok(None), None, None).expect("the child's site");
    let mut host = site
        .code_host(&Actor::Anonymous, Caller::new("platform"))
        .expect("a code host handle");
    let first = std::num::NonZeroU32::new(100).expect("a hundred");
    assert!(host.recent_releases(first).is_ok(), "the read was served");
    // A call's line is written after its end went out and before the
    // next call is read: this question waits for the read's line.
    let _ = site.meter();
    drop(host);
    drop(site);
    drop(child);
    let whole = fs::read_to_string(&record).unwrap_or_default();
    let lines: Vec<Vec<&str>> = whole
        .lines()
        .map(|l| l.split('\t').collect())
        .filter(|w: &Vec<&str>| w.get(2) == Some(&"recent-releases"))
        .collect();
    assert_eq!(lines.len(), 1, "one line of the read: {whole:?}");
    let words = &lines[0];
    assert_eq!(words.len(), 6, "{whole:?}");
    assert!(words[0].parse::<i64>().is_ok_and(|t| t > 0), "{whole:?}");
    assert_eq!(
        &words[1..5],
        ["code-host", "recent-releases", "console", "ok"]
    );
    assert!(words[5].parse::<u32>().is_ok(), "{whole:?}");
    let _ = fs::remove_dir_all(&dir);
}
