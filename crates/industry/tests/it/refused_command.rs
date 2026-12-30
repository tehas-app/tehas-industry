//! `industry loop --once` with a refused factory (#1308): a loop that has
//! never loaded it sets no limit and exits 78, before any machine. The
//! keeping of the last copy is the loop's (industry-loop's refused.rs).

use std::path::{Path, PathBuf};
use std::process;

use testing::TestDir;

use testing::copy_tree;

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
    // An incus of the test's alone, which writes down what it is asked.
    let asked = d.path().join("asked");
    let machine = format!("#!/bin/sh\necho \"$*\" >> '{}'\nexit 1\n", asked.display());
    let (bin, _) = crate::gate::fake_bin_with(&d, &machine);
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["loop", "--once", "--repo"])
        .arg(&repo)
        .arg("--state")
        .arg(&state)
        .env("PATH", &bin)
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
    let asked = std::fs::read_to_string(&asked).unwrap_or_default();
    assert_eq!(asked, "", "a machine was asked");
}
