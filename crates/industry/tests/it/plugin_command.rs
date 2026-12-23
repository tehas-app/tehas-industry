//! `industry plugin list` and `industry plugin disable`, on a clone of the
//! settings repository (#3232).

use std::process::{Command, Output};

use testing::TestDir;

/// A clone of the example's settings with `notes`, on for `acme-web`, and
/// `memo`, held by its commit alone and on for none.
fn clone() -> TestDir {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let dir = TestDir::new("industry-plugin-command");
    testing::copy_example(&example, &dir, settings::adapter_cert_set);
    let toml = dir.join("industry.toml");
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let text = std::fs::read_to_string(&toml).unwrap()
        + &format!(
            r#"
[[plugin]]
name = "notes"
repo = "https://example.org/notes"
version = "1.2.0"
commit = "{commit}"
ceiling = "view"
grants = "view"
factories = ["acme-web"]

[[plugin]]
name = "memo"
repo = "https://example.org/memo"
commit = "{commit}"
ceiling = "view"
"#
        );
    std::fs::write(&toml, text).unwrap();
    dir
}

fn plugin(repo: &TestDir, words: &[&str]) -> (Option<i32>, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_industry"))
        .arg("plugin")
        .args(words)
        .arg("--repo")
        .arg(repo.path())
        .output()
        .unwrap();
    (
        status.code(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

#[test]
fn the_list_says_each_version_and_where_it_is_on() {
    let (code, out, err) = plugin(&clone(), &["list"]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        out,
        "NAME   VERSION  COMMIT        ON FOR\n\
         notes  1.2.0    0123456789ab  acme-web\n\
         memo   -        0123456789ab  -\n"
    );
    assert_eq!(
        err,
        "industry: this release of industry gives no factory a plugin yet\n"
    );
}

#[test]
fn a_disable_says_what_it_changed_and_what_comes_next() {
    let repo = clone();
    let (code, _, err) = plugin(&repo, &["disable", "notes", "--factory", "acme-web"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(err.contains("plugin notes: off for acme-web"), "{err}");
    assert!(err.contains("open a pull request"), "{err}");
    // The kit has no word for plugins yet, so no step is named: a drain and
    // a create of the factory would change nothing.
    assert!(err.contains("gives no factory a plugin yet"), "{err}");
    assert!(!err.contains("sudo"), "{err}");
    let (_, out, _) = plugin(&repo, &["list"]);
    assert!(out.contains("notes  1.2.0    0123456789ab  -\n"), "{out}");
    // Again, there is nothing to do and nothing to review.
    let (code, _, err) = plugin(&repo, &["disable", "notes", "--all"]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        err,
        "industry: plugin notes: off already; nothing changed\n"
    );
}

/// Where it goes off is said, never guessed: a disable names its factories
/// or says all.
#[test]
fn a_disable_that_does_not_say_where_is_a_usage() {
    let repo = clone();
    let was = std::fs::read(repo.join("industry.toml")).unwrap();
    for words in [
        &["disable", "notes"][..],
        &["disable", "--all"],
        &["disable", "notes", "memo", "--all"],
        &["remove", "notes", "--all"],
        &["disable", "notes", "--all", "--factory", "acme-web"],
        &["list", "notes"],
        &["list", "--all"],
        &["list", "--factory", "acme-web"],
    ] {
        assert_eq!(plugin(&repo, words).0, Some(64), "{words:?}");
    }
    assert_eq!(std::fs::read(repo.join("industry.toml")).unwrap(), was);
}

#[test]
fn a_disable_of_a_name_the_settings_do_not_have_changes_nothing() {
    let repo = clone();
    let (code, _, err) = plugin(&repo, &["disable", "nots", "--all"]);
    assert_eq!(code, Some(78), "{err}");
    assert!(err.contains("it lists notes, memo"), "{err}");
}
