//! `cargo xtask config-check --settings <path>`, on the cleaned fixture
//! tree in tests/fixtures/config-check: acme holds every key the 2.0
//! rewrite takes out, example-org loads as it is, and broken has no
//! `[backend]`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config-check")
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

/// A settings checkout holding the fixture instances `names`.
fn checkout(names: &[&str]) -> testing::TestDir {
    let dir = testing::TestDir::new("xtask-config-check");
    for n in names {
        copy(&fixtures().join(n), &dir.join(n));
    }
    dir
}

/// Every file under `dir`, with its text.
fn files(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(files(&p));
        } else {
            out.push((p.clone(), std::fs::read_to_string(&p).unwrap()));
        }
    }
    out.sort();
    out
}

fn xtask(args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .output()
        .unwrap();
    (out.status.code(), String::from_utf8(out.stdout).unwrap())
}

#[test]
fn each_instance_is_rewritten_on_a_copy_and_loaded() {
    let dir = checkout(&["acme", "example-org"]);
    let before = files(&dir);
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&dir, &scratch.join("copies"));
    assert!(!checked.failed, "{:#?}", checked.lines);
    let changed: Vec<&String> = checked
        .lines
        .iter()
        .filter(|l| l.starts_with("changed acme: "))
        .collect();
    assert_eq!(changed.len(), 4, "{:#?}", checked.lines);
    assert_eq!(
        checked.lines[0],
        "changed acme: industry.toml: [disk] pause_above dropped: the pause step is gone, and \
         on a low disk the factory's own cycle stop acts"
    );
    assert!(changed[3].starts_with("changed acme: industry.toml: [workshop] host_label dropped"));
    assert_eq!(
        checked.lines[4..],
        [
            "pass acme/acme-web",
            "pass acme",
            "pass example-org/web",
            "pass example-org"
        ]
    );
    assert_eq!(files(&dir), before, "the checkout is only read");
}

#[test]
fn an_instance_that_does_not_load_fails_with_its_reason() {
    let dir = checkout(&["broken", "example-org"]);
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&dir, &scratch.join("copies"));
    assert!(checked.failed);
    assert_eq!(
        checked.lines,
        [
            "fail broken: industry.toml: no [backend]",
            "pass example-org/web",
            "pass example-org"
        ]
    );
}

/// Each factory loaded has its own line, in name order, before its
/// instance's, so the lines show what the check covered.
#[test]
fn each_factory_loaded_has_its_line_before_the_instance() {
    let dir = checkout(&["example-org"]);
    let factories = dir.join("example-org/factories");
    copy(&factories.join("web"), &factories.join("api"));
    let env = factories.join("api/instance.env");
    let text = std::fs::read_to_string(&env).unwrap();
    std::fs::write(&env, text.replace("example-org/web", "example-org/api")).unwrap();
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&dir, &scratch.join("copies"));
    assert_eq!(
        checked.lines,
        [
            "pass example-org/api",
            "pass example-org/web",
            "pass example-org"
        ]
    );
}

#[test]
fn a_tree_with_no_instance_fails() {
    let dir = testing::TestDir::new("xtask-config-check-empty");
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&dir, &scratch.join("copies"));
    assert!(checked.failed);
    assert_eq!(checked.lines.len(), 1);
    assert!(
        checked.lines[0].ends_with(": no instance directory (one with industry.toml) under it")
    );
}

#[test]
fn the_instance_is_named_by_its_directory() {
    let dir = checkout(&["example-org"]);
    let one = dir.join("example-org");
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&one, &scratch.join("copies"));
    assert_eq!(checked.lines, ["pass example-org/web", "pass example-org"]);
    // A directory under an instance is not searched for another.
    copy(&fixtures().join("broken"), &one.join("docs/nested"));
    let checked = xtask::config_check(&dir, &scratch.join("again"));
    assert_eq!(checked.lines, ["pass example-org/web", "pass example-org"]);
}

#[test]
fn the_exit_status_says_pass_fail_or_no_settings() {
    let (code, out) = xtask(&["config-check"]);
    assert_eq!((code, out.as_str()), (Some(78), ""));
    let (code, _) = xtask(&["config-check", "--settings"]);
    assert_eq!(code, Some(78));
    let missing = testing::TestDir::new("xtask-config-check-missing");
    let (code, _) = xtask(&[
        "config-check",
        "--settings",
        &missing.join("none").display().to_string(),
    ]);
    assert_eq!(code, Some(78));

    let good = checkout(&["example-org"]);
    let (code, out) = xtask(&["config-check", "--settings", &good.display().to_string()]);
    assert_eq!(
        (code, out.as_str()),
        (Some(0), "pass example-org/web\npass example-org\n")
    );

    let bad = checkout(&["broken"]);
    let (code, out) = xtask(&["config-check", "--settings", &bad.display().to_string()]);
    assert_eq!(
        (code, out.as_str()),
        (Some(1), "fail broken: industry.toml: no [backend]\n")
    );
}
