//! The lowest tehas release industry supports: `industry settings check`
//! refuses a factory whose tag is older, and names the version.

use std::path::Path;
use std::process::Command;

use testing::TestDir;

fn example_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example")
}

fn example() -> settings::Settings {
    settings::load(&example_dir()).unwrap()
}

fn with_tag(tag: &str) -> settings::Settings {
    let mut s = example();
    s.factories.get_mut("acme-web").unwrap().tag = tag.to_owned();
    s
}

#[test]
fn the_example_is_in_the_supported_range() {
    assert_eq!(
        industry::lifecycle::unsupported(&example()),
        Vec::<String>::new()
    );
}

#[test]
fn the_lowest_release_and_newer_ones_are_supported() {
    for tag in [factory_api::LOWEST, "v0.25.3", "v0.26.0", "v1.0.0"] {
        assert_eq!(
            industry::lifecycle::unsupported(&with_tag(tag)),
            Vec::<String>::new(),
            "{tag}"
        );
    }
}

#[test]
fn an_older_release_is_refused_with_the_lowest_version_named() {
    for tag in ["v0.25.0", "v0.25.1-rc.1", "v0.24.9", "v0.10.2"] {
        let said = industry::lifecycle::unsupported(&with_tag(tag));
        assert_eq!(said.len(), 1, "{tag}: {said:?}");
        assert!(
            said[0].starts_with("factories/acme-web/factory.toml"),
            "{said:?}"
        );
        assert!(said[0].contains(tag), "{said:?}");
        assert!(said[0].contains(factory_api::LOWEST), "{said:?}");
    }
}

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

fn check(repo: &Path) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["settings", "check", "--repo"])
        .arg(repo)
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), said)
}

#[test]
fn settings_check_refuses_a_factory_below_the_lowest_release() {
    let d = TestDir::new("industry-supported");
    let repo = d.path().join("settings");
    copy_tree(&example_dir(), &repo);
    let (code, said) = check(&repo);
    assert_eq!(code, Some(0), "{said}");

    let toml = repo.join("factories/acme-web/factory.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let old = text.replacen(
        &format!("tag = \"{}\"", factory_api::LOWEST),
        "tag = \"v0.24.9\"",
        1,
    );
    assert_ne!(old, text, "the example names the lowest release");
    std::fs::write(&toml, old).unwrap();
    let (code, said) = check(&repo);
    assert_eq!(code, Some(78), "{said}");
    assert!(said.contains("v0.24.9"), "{said}");
    assert!(said.contains(factory_api::LOWEST), "{said}");
    assert!(!said.contains("the settings are good"), "{said}");
}
