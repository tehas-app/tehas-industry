//! The reader a deploy and a rollback use: an app's tags and one file at one
//! of them, read through a `gh` of the test's own, only ever as the app's
//! own token.

use std::path::{Path, PathBuf};
use std::time::Duration;

// The deploy path builds its reader through this same path, so a reader
// hung on any other `Gh` does not compile here.
use millwright::github::Gh;
use testing::{TestDir, write_exe};

const TOKEN: &str = "ghs_not_a_real_deploy_token_0123";
const REPO: &str = "acme/web";
const BOUND: Duration = Duration::from_secs(10);

/// A `gh` that records its arguments, one per line, and the tokens it was
/// given, then runs `body`.
fn fake(dir: &Path, body: &str) -> PathBuf {
    let gh = dir.join("gh");
    write_exe(
        &gh,
        &format!(
            "#!/bin/bash\nprintf '%s\\n' \"$@\" >>'{args}'\n\
             printf 'GH_TOKEN=%s\\nGITHUB_TOKEN=%s\\n' \"$GH_TOKEN\" \"$GITHUB_TOKEN\" >'{env}'\n{body}\n",
            args = dir.join("args").display(),
            env = dir.join("env").display(),
        ),
    );
    gh
}

fn reader(dir: &Path, body: &str) -> Gh {
    Gh::new(TOKEN.to_owned()).with_program(fake(dir, body), BOUND)
}

fn args(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("args")).unwrap_or_default()
}

fn ran(dir: &Path) -> bool {
    dir.join("args").exists()
}

#[test]
fn the_tags_come_back_verbatim_and_in_githubs_order() {
    let dir = TestDir::new("deploy-reader-tags");
    let gh = reader(
        &dir,
        r#"echo '[[{"name":"v1.2.0"},{"name":"v1.10.0-rc.1"}],[{"name":"v1.1.0"}]]'"#,
    );
    assert_eq!(
        gh.tags(REPO).unwrap(),
        ["v1.2.0", "v1.10.0-rc.1", "v1.1.0"],
        "every page, unordered and unfiltered"
    );
    assert_eq!(
        args(&dir),
        "api\n--paginate\n--slurp\nrepos/acme/web/tags?per_page=100\n"
    );
}

#[test]
fn a_malformed_tag_name_comes_back_unchanged() {
    let dir = TestDir::new("deploy-reader-malformed");
    let gh = reader(
        &dir,
        r#"echo '[[{"name":"not a tag; rm -rf"},{"name":"v1.0.0"}]]'"#,
    );
    assert_eq!(
        gh.tags(REPO).unwrap(),
        ["not a tag; rm -rf", "v1.0.0"],
        "the caller's filter rejects it, not the reader"
    );
}

#[test]
fn the_token_is_in_the_environment_never_on_the_command_line() {
    let dir = TestDir::new("deploy-reader-env");
    let gh = reader(&dir, "echo '[[]]'");
    assert!(gh.tags(REPO).unwrap().is_empty());
    assert!(!args(&dir).contains(TOKEN), "{}", args(&dir));
    let env = std::fs::read_to_string(dir.join("env")).unwrap();
    assert!(env.contains(&format!("GH_TOKEN={TOKEN}\n")), "{env}");
    assert!(
        env.contains("GITHUB_TOKEN=\n"),
        "an inherited GITHUB_TOKEN does not ride along: {env}"
    );
}

#[test]
fn a_repo_that_is_not_there_is_an_error_naming_it() {
    let dir = TestDir::new("deploy-reader-404");
    let gh = reader(
        &dir,
        r#"echo '{"message":"Not Found","status":"404"}'; echo 'gh: Not Found (HTTP 404)' >&2; exit 1"#,
    );
    let e = gh.tags(REPO).unwrap_err();
    assert!(e.contains(REPO), "{e}");
    assert!(e.contains("HTTP 404"), "{e}");
    let e = gh.file_at(REPO, "v1.0.0", ".tehas/release").unwrap_err();
    assert!(e.contains(REPO) && e.contains("HTTP 404"), "{e}");
}

#[test]
fn a_rate_limit_is_an_error_naming_the_repo() {
    let dir = TestDir::new("deploy-reader-rate");
    let gh = reader(
        &dir,
        "echo 'gh: API rate limit exceeded for installation ID 1. (HTTP 403)' >&2; exit 1",
    );
    let e = gh.tags(REPO).unwrap_err();
    assert!(e.contains(REPO), "{e}");
    assert!(e.contains("rate limit"), "{e}");
}

#[test]
fn a_body_that_is_not_a_list_is_an_error_not_an_empty_list() {
    let dir = TestDir::new("deploy-reader-object");
    let gh = reader(
        &dir,
        r#"echo '[{"message":"API rate limit exceeded","documentation_url":"x"}]'"#,
    );
    let e = gh.tags(REPO).unwrap_err();
    assert!(e.contains(REPO) && e.contains("rate limit"), "{e}");

    let dir = TestDir::new("deploy-reader-object-top");
    let gh = reader(&dir, r#"echo '{"message":"Bad credentials"}'"#);
    let e = gh.tags(REPO).unwrap_err();
    assert!(e.contains("Bad credentials"), "{e}");

    let dir = TestDir::new("deploy-reader-noname");
    let gh = reader(&dir, r#"echo '[[{"commit":{}}]]'"#);
    assert!(gh.tags(REPO).is_err());
}

#[test]
fn an_answer_that_is_not_utf8_is_an_error_naming_the_repo() {
    let dir = TestDir::new("deploy-reader-utf8");
    let gh = reader(&dir, r"printf '\xff\xfe\x00'");
    let e = gh.tags(REPO).unwrap_err();
    assert!(e.contains(REPO) && e.contains("not UTF-8"), "{e}");
    let e = gh.file_at(REPO, "v1.0.0", ".tehas/release").unwrap_err();
    assert!(e.contains(REPO) && e.contains("not UTF-8"), "{e}");
}

#[test]
fn a_file_is_read_raw_at_the_tag() {
    let dir = TestDir::new("deploy-reader-file");
    let gh = reader(&dir, "printf 'schema = 4\\n'");
    assert_eq!(
        gh.file_at(REPO, "v1.2.0+build", ".tehas/release").unwrap(),
        "schema = 4\n"
    );
    assert_eq!(
        args(&dir),
        "api\n-H\nAccept: application/vnd.github.raw\n\
         repos/acme/web/contents/.tehas/release?ref=v1.2.0%2Bbuild\n"
    );
}

#[test]
fn a_path_out_of_the_repository_is_refused_before_gh_runs() {
    let dir = TestDir::new("deploy-reader-path");
    let gh = reader(&dir, "echo x");
    assert!(gh.file_at(REPO, "v1.0.0", "../etc/passwd").is_err());
    assert!(gh.file_at(REPO, "", ".tehas/release").is_err());
    assert!(gh.tags("not-a-repo").is_err());
    assert!(!ran(&dir));
}

#[test]
fn the_ambient_login_is_never_used_for_a_deploy_read() {
    let dir = TestDir::new("deploy-reader-ambient");
    let gh = Gh::ambient().with_program(fake(&dir, "echo '[[]]'"), BOUND);
    let e = gh.tags(REPO).unwrap_err();
    assert!(e.contains("own token"), "{e}");
    assert!(gh.file_at(REPO, "v1.0.0", ".tehas/release").is_err());

    let empty = Gh::new(String::new()).with_program(fake(&dir, "echo '[[]]'"), BOUND);
    assert!(empty.tags(REPO).is_err(), "an empty token is no token");
    assert!(!ran(&dir), "gh never ran as the caller's own login");
}
