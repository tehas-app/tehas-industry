//! The reader a deploy and a rollback use: an app's tags and one file at one
//! of them, read from a fake GitHub of the test's own, only ever as the app's
//! own token.

use std::path::Path;
use std::time::Duration;

// The deploy path builds its reader through this same path, so a reader
// hung on any other `Gh` does not compile here.
use millwright::github::Gh;
use testing::fake_http::{Answer, Asked, Server};
use testing::{TestDir, write_exe};

const TOKEN: &str = "ghs_not_a_real_deploy_token_0123";
const REPO: &str = "acme/web";

fn reader(fake: &Server) -> Gh {
    Gh::new(TOKEN.to_owned()).with_api(&fake.url)
}

fn fake(answer: impl Fn(&Asked) -> Answer + Send + Sync + 'static) -> Server {
    Server::start(answer)
}

#[test]
fn the_tags_come_back_verbatim_and_in_githubs_order() {
    let root = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let seen = std::sync::Arc::clone(&root);
    let f = fake(move |a| {
        if a.path.contains("page=2") {
            Answer::new(200, r#"[{"name":"v1.1.0"}]"#)
        } else {
            let root = seen.lock().unwrap().clone();
            Answer::new(200, r#"[{"name":"v1.2.0"},{"name":"v1.10.0-rc.1"}]"#).with_header(
                "link",
                &format!("<{root}/repositories/9/tags?per_page=100&page=2>; rel=\"next\""),
            )
        }
    });
    root.lock().unwrap().clone_from(&f.url);
    assert_eq!(
        reader(&f).tags(REPO).unwrap(),
        ["v1.2.0", "v1.10.0-rc.1", "v1.1.0"],
        "every page, unordered and unfiltered"
    );
    assert_eq!(
        f.lines(),
        "GET /repos/acme/web/tags?per_page=100\n\
         GET /repositories/9/tags?per_page=100&page=2\n"
    );
}

#[test]
fn a_malformed_tag_name_comes_back_unchanged() {
    let f = fake(|_| Answer::new(200, r#"[{"name":"not a tag; rm -rf"},{"name":"v1.0.0"}]"#));
    assert_eq!(
        reader(&f).tags(REPO).unwrap(),
        ["not a tag; rm -rf", "v1.0.0"],
        "the caller's filter rejects it, not the reader"
    );
}

#[test]
fn the_token_is_a_sensitive_header_never_in_the_address() {
    let f = fake(|_| Answer::new(200, "[]"));
    assert!(reader(&f).tags(REPO).unwrap().is_empty());
    let a = &f.asked()[0];
    assert!(!a.path.contains(TOKEN), "{}", a.path);
    assert_eq!(
        a.header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
}

#[test]
fn a_repo_that_is_not_there_is_an_error_naming_it() {
    let f = fake(|_| Answer::new(404, r#"{"message":"Not Found","status":"404"}"#));
    let e = reader(&f).tags(REPO).unwrap_err();
    assert!(e.contains(REPO), "{e}");
    assert!(e.contains("404") && e.contains("Not Found"), "{e}");
    let e = reader(&f)
        .file_at(REPO, "v1.0.0", ".tehas/release")
        .unwrap_err();
    assert!(e.contains(REPO) && e.contains("404"), "{e}");
}

#[test]
fn a_rate_limit_is_an_error_naming_the_repo() {
    let f = fake(|_| {
        Answer::new(
            403,
            r#"{"message":"API rate limit exceeded for installation ID 1."}"#,
        )
    });
    let e = reader(&f).tags(REPO).unwrap_err();
    assert!(e.contains(REPO), "{e}");
    assert!(e.contains("rate limit"), "{e}");
}

#[test]
fn a_body_that_is_not_a_list_is_an_error_not_an_empty_list() {
    let f = fake(|_| Answer::new(200, r#"{"message":"Bad credentials"}"#));
    let e = reader(&f).tags(REPO).unwrap_err();
    assert!(e.contains(REPO) && e.contains("Bad credentials"), "{e}");

    let f = fake(|_| Answer::new(200, r#"[{"commit":{}}]"#));
    assert!(reader(&f).tags(REPO).is_err());

    let f = fake(|_| Answer::new(200, "not json"));
    assert!(reader(&f).tags(REPO).is_err());
}

#[test]
fn a_file_that_is_not_utf8_is_an_error_naming_the_repo() {
    let f = fake(|_| Answer::new(200, vec![0xff, 0xfe, 0x00]));
    let e = reader(&f)
        .file_at(REPO, "v1.0.0", ".tehas/release")
        .unwrap_err();
    assert!(e.contains(REPO) && e.contains("not UTF-8"), "{e}");
}

#[test]
fn a_file_is_read_raw_at_the_tag() {
    let f = fake(|_| Answer::new(200, "schema = 4\n"));
    assert_eq!(
        reader(&f)
            .file_at(REPO, "v1.2.0+build", ".tehas/release")
            .unwrap(),
        "schema = 4\n"
    );
    let a = &f.asked()[0];
    assert_eq!(
        a.line(),
        "GET /repos/acme/web/contents/.tehas/release?ref=v1.2.0%2Bbuild"
    );
    assert_eq!(a.header("accept"), Some("application/vnd.github.raw"));
}

#[test]
fn a_path_out_of_the_repository_is_refused_before_anything_is_sent() {
    let f = fake(|_| Answer::new(200, "x"));
    let gh = reader(&f);
    assert!(gh.file_at(REPO, "v1.0.0", "../etc/passwd").is_err());
    assert!(gh.file_at(REPO, "", ".tehas/release").is_err());
    assert!(gh.tags("not-a-repo").is_err());
    assert!(f.asked().is_empty());
}

/// A `gh` that would give a token, and logs that it was asked.
fn logged_in(dir: &Path) -> std::path::PathBuf {
    let gh = dir.join("gh");
    write_exe(
        &gh,
        &format!(
            "#!/bin/bash\necho \"$*\" >>'{}'\necho gho_the_callers_own\n",
            dir.join("args").display()
        ),
    );
    gh
}

#[test]
fn the_ambient_login_is_never_used_for_a_deploy_read() {
    let dir = TestDir::new("deploy-reader-ambient");
    let f = fake(|_| Answer::new(200, "[]"));
    let gh = Gh::ambient()
        .with_program(logged_in(&dir), Duration::from_secs(10))
        .with_api(&f.url);
    let e = gh.tags(REPO).unwrap_err();
    assert!(e.contains("own token"), "{e}");
    assert!(gh.file_at(REPO, "v1.0.0", ".tehas/release").is_err());

    let empty = Gh::new(String::new()).with_api(&f.url);
    assert!(empty.tags(REPO).is_err(), "an empty token is no token");
    assert!(!dir.join("args").exists(), "gh was never asked for a token");
    assert!(f.asked().is_empty(), "nothing went to GitHub");
}
