//! `industry loop --once` with a refused factory (#1308): a loop that has
//! never loaded it sets no limit and exits 78, before any machine. The
//! keeping of the last copy is the loop's (industry-loop's refused.rs).

use std::path::{Path, PathBuf};
use std::process;

use testing::TestDir;

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The example settings with acme-api beside acme-web.
pub(super) fn two_factories(d: &TestDir) -> PathBuf {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let repo = d.path().join("repo");
    copy_tree(&example, &repo);
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
    copy_tree(
        &repo.join("factories/acme-web"),
        &repo.join("factories/acme-api"),
    );
    repo
}

fn refuse_acme_api(repo: &Path) {
    std::fs::write(repo.join("factories/acme-api/sandbox.txt"), "\n").unwrap();
}

/// A loop that has never loaded the refused factory cannot count what it
/// runs: the turn sets no limit, and `--once` exits 78, before any machine.
#[test]
fn a_first_turn_with_a_refused_factory_sets_no_limit() {
    let d = TestDir::new("industry-refused");
    let repo = two_factories(&d);
    refuse_acme_api(&repo);
    let state = d.path().join("state");
    // No incus on the PATH: any machine the turn touched would fail it
    // another way.
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["loop", "--once", "--repo"])
        .arg(&repo)
        .arg("--state")
        .arg(&state)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(
        err.contains("factories/acme-api is refused for its own files"),
        "{err}"
    );
    assert!(
        err.contains("no limits set this turn: this loop has not loaded acme-api before"),
        "{err}"
    );
}
