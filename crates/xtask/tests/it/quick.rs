//! Which tests `cargo xtask quick` runs for a change.

use std::collections::BTreeSet;

use xtask::quick::{Tests, package_name, test_args, tests_for};

fn package(dir: &str) -> Option<String> {
    match dir {
        "web-kit" => Some("web-kit".into()),
        "workshop" => Some("workshop".into()),
        "settings" => Some("settings".into()),
        _ => None,
    }
}

fn paths(p: &[&str]) -> Vec<String> {
    p.iter().map(|s| s.to_string()).collect()
}

fn packages(p: &[&str]) -> Tests {
    Tests::Packages(p.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>())
}

#[test]
fn a_change_in_crates_tests_those_crates_once_each() {
    let changed = paths(&[
        "crates/workshop/src/lib.rs",
        "crates/settings/tests/it/settings.rs",
        "crates/workshop/assets/chat.js",
    ]);
    assert_eq!(
        tests_for(&changed, package),
        packages(&["settings", "workshop"])
    );
}

#[test]
fn docs_alone_run_no_test() {
    assert_eq!(
        tests_for(&paths(&["docs/plans/x.md"]), package),
        Tests::None
    );
    assert_eq!(tests_for(&[], package), Tests::None);
}

#[test]
fn a_change_outside_one_crate_runs_every_test() {
    for outside in [
        "Cargo.lock",
        "Cargo.toml",
        "vendor/tehas/host/labels.tsv",
        "scripts/verify.sh",
        "AGENTS.md",
        "crates/not-a-package/x.rs",
        "crates/README.md",
    ] {
        let changed = paths(&["crates/workshop/src/lib.rs", outside]);
        assert_eq!(tests_for(&changed, package), Tests::All, "{outside}");
    }
}

#[test]
fn the_arguments_name_each_package() {
    assert_eq!(test_args(&Tests::None), None);
    assert_eq!(
        test_args(&Tests::All).unwrap(),
        ["test", "--locked", "--all-targets", "--workspace"]
    );
    assert_eq!(
        test_args(&packages(&["settings", "web-kit"])).unwrap(),
        [
            "test",
            "--locked",
            "--all-targets",
            "-p",
            "settings",
            "-p",
            "web-kit"
        ]
    );
}

#[test]
fn the_package_name_is_the_one_under_package() {
    let toml =
        "[package]\nname = \"industry-x\"\nversion = \"0.1.0\"\n\n[dependencies]\nname = \"1\"\n";
    assert_eq!(package_name(toml).as_deref(), Some("industry-x"));
    assert_eq!(package_name("[dependencies]\nname = \"1\"\n"), None);
}

#[test]
fn every_crate_folder_has_a_package_name() {
    let root = xtask::root();
    for entry in std::fs::read_dir(root.join("crates")).unwrap() {
        let path = entry.unwrap().path();
        if path.join("Cargo.toml").is_file() {
            let dir = path.file_name().unwrap().to_str().unwrap().to_string();
            assert!(xtask::quick::package_of(&root, &dir).is_some(), "{dir}");
        }
    }
}
