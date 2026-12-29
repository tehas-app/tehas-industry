//! Which tests `cargo xtask quick` runs for a change.

use std::collections::BTreeSet;

use xtask::quick::{
    BUILD, DOCS_READERS, Executable, Tests, executables, gate_tests, package_name, selection_line,
    tests_for,
};

fn package(dir: &str) -> Option<String> {
    match dir {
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
        "crates/workshop/src/ui.rs",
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

/// A ticket's parts are drawn by the Interface's crates through one module, so
/// either moving may move a part: the frozen parts run for both.
#[test]
fn a_new_interface_and_its_seam_run_the_frozen_parts() {
    let root = xtask::root();
    let seam = "crates/workshop/src/ui.rs";
    assert!(root.join(seam).is_file());
    assert_eq!(
        tests_for(&paths(&[seam]), |dir| xtask::quick::package_of(&root, dir)),
        packages(&["workshop"])
    );
    let its = std::fs::read_to_string(root.join("crates/workshop/tests/it/main.rs")).unwrap();
    assert!(its.lines().any(|l| l == "mod pages_frozen;"));

    for pin in [&["Cargo.toml", "Cargo.lock"][..], &["Cargo.lock"]] {
        assert_eq!(tests_for(&paths(pin), package), Tests::All, "{pin:?}");
    }
}

#[test]
fn the_test_executables_are_read_from_cargo_s_messages() {
    let messages = r#"{"reason":"compiler-artifact","manifest_path":"/r/crates/settings/Cargo.toml","profile":{"test":true},"executable":"/t/deps/it-1"}
{"reason":"compiler-artifact","manifest_path":"/r/crates/settings/Cargo.toml","profile":{"test":false},"executable":null}
{"reason":"compiler-artifact","manifest_path":"/r/crates/xtask/Cargo.toml","profile":{"test":false},"executable":"/t/xtask"}
{"reason":"build-finished","success":true}
not json"#;
    assert_eq!(
        executables(messages),
        [Executable {
            package_dir: "/r/crates/settings".into(),
            path: "/t/deps/it-1".into(),
        }]
    );
}

#[test]
fn the_build_is_the_gate_s_build_of_every_test() {
    for arg in ["--workspace", "--all-targets", "--locked", "--no-run"] {
        assert!(BUILD.contains(&arg), "{arg}");
    }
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

#[test]
fn the_gate_tests_the_readers_of_docs_for_a_change_in_docs() {
    assert_eq!(
        gate_tests(&paths(&["docs/plans/x.md"]), package),
        packages(&["workshop", "xtask"])
    );
    assert_eq!(
        gate_tests(
            &paths(&["docs/a.md", "crates/settings/src/lib.rs"]),
            package
        ),
        packages(&["settings", "workshop", "xtask"])
    );
    assert_eq!(gate_tests(&[], package), Tests::None);
    assert_eq!(
        gate_tests(
            &paths(&["crates/workshop/src/lib.rs", "Cargo.lock"]),
            package
        ),
        Tests::All
    );
}

#[test]
fn every_reader_of_docs_is_a_package() {
    let root = xtask::root();
    for name in DOCS_READERS {
        assert!(
            xtask::quick::package_of(&root, name).as_deref() == Some(name),
            "{name}"
        );
    }
}

#[test]
fn the_gate_s_line_names_each_package_with_what_depends_on_it() {
    assert_eq!(selection_line(&Tests::None), "none");
    assert_eq!(selection_line(&Tests::All), "all");
    assert_eq!(
        selection_line(&packages(&["settings", "workshop"])),
        "filter rdeps(=settings) | rdeps(=workshop)"
    );
}
