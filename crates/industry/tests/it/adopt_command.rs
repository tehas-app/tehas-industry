//! `industry factory adopt` from the command line: a bad source and the
//! host's form of the command exit 78 before anything runs.

use std::path::{Path, PathBuf};
use std::process;

#[test]
fn bad_source_exits_78() {
    let root = testing::TestDir::new("industry-adopt-test");
    let repo = root.join("repo");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
    let run = |from: &str, factory: &str| {
        process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(["factory", "adopt", factory, "--repo"])
            .arg(&repo)
            .args(["--from", from])
            .env("PATH", "")
            .output()
            .unwrap()
    };
    let out = run("boss@host;rm", "acme-web");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(err.contains("boss@host;rm"), "{err}");
    let out = run("boss@192.0.2.7", "no-such-factory");
    assert_eq!(out.status.code(), Some(78), "a factory not in the settings");
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target: PathBuf = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

#[test]
fn the_host_form_parses_and_reaches_adopt() {
    let root = testing::TestDir::new("industry-adopt-form");
    let repo = root.join("repo");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
    // Root's form: explicit --repo, no --secrets. A bad source exits 78 from
    // adopt's own check, which a parse failure (usage) would not.
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["factory", "adopt", "acme-web", "--repo"])
        .arg(&repo)
        .args(["--from", "no-at-sign"])
        .env("PATH", "")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(err.contains("no-at-sign"), "{err}");
}
