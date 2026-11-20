//! A factory refused for its own files (#1308): the loop keeps the copy of
//! it the last turn loaded, so what it runs is still counted, and stops
//! setting limits only when it has none.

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
fn two_factories(d: &TestDir) -> PathBuf {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let repo = d.path().join("repo");
    copy_tree(&example, &repo);
    copy_tree(
        &repo.join("factories/acme-web"),
        &repo.join("factories/acme-api"),
    );
    repo
}

fn refuse_acme_api(repo: &Path) {
    std::fs::write(repo.join("factories/acme-api/sandbox.txt"), "\n").unwrap();
}

#[test]
fn the_last_copy_of_a_refused_factory_is_kept() {
    let d = TestDir::new("industry-refused");
    let repo = two_factories(&d);
    let last = settings::load_each(&repo).unwrap();
    assert!(last.refused.is_empty());
    refuse_acme_api(&repo);

    let mut current = settings::load_each(&repo).unwrap();
    assert!(!current.factories.contains_key("acme-api"));
    industry::refused::keep_last(&mut current, Some(&last)).unwrap();
    assert_eq!(current.factories["acme-api"], last.factories["acme-api"]);
    assert!(current.refused.contains_key("acme-api"), "still refused");

    let mut first = settings::load_each(&repo).unwrap();
    assert_eq!(
        industry::refused::keep_last(&mut first, None),
        Err(vec!["acme-api".to_owned()]),
        "no copy, so what it runs cannot be counted"
    );
}

#[test]
fn the_lines_say_each_refused_factory_and_its_problems() {
    let refused = settings::Refused::from([(
        "acme-api".to_owned(),
        vec!["factories/acme-api/sandbox.txt: not a file a factory has".to_owned()],
    )]);
    assert_eq!(
        industry::refused::lines(&refused),
        [
            "factories/acme-api is refused for its own files; the others go on:",
            "  factories/acme-api/sandbox.txt: not a file a factory has",
        ]
    );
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
