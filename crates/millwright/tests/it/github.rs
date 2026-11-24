//! The release tracker's GitHub, through `Gh`, against a fake GitHub of
//! the test's own, with the ambient token asked of a `gh` of the test's
//! own. Every other verb reads through tehas's ports since I4 slice 16,
//! and `gh`'s own login is tested in github-client (`gh_login`).

use std::path::Path;
use std::time::Duration;

use millwright::github::{Gh, TrackerGh, api_root};
use millwright::release::Tracker as _;
use testing::fake_http::Answer;
use testing::{TestDir, write_exe};

/// The bound for a `gh` that answers at once: a loaded host can take some
/// seconds to start a shell.
const ANSWERS: Duration = Duration::from_secs(30);
const TOKEN: &str = "gho_not_a_real_token_0123";

/// A `gh` that answers `auth token` with [`TOKEN`] and logs each call.
fn logged_in(dir: &Path) -> Gh {
    let gh = dir.join("gh");
    write_exe(
        &gh,
        &format!(
            "#!/bin/bash\necho \"$*\" >>'{}'\necho {TOKEN}\n",
            dir.join("gh.log").display()
        ),
    );
    Gh::ambient().with_program(gh, ANSWERS)
}

#[test]
fn the_ambient_token_is_asked_once_and_sent_as_a_bearer() {
    let dir = TestDir::new("millwright-github-bearer");
    let fake = testing::fake_http::start_with(|_| Answer::new(200, "[]"));
    let t = TrackerGh::new(logged_in(&dir).with_api(&fake.url), "acme/acme-web");
    assert_eq!(t.latest_release().unwrap(), None);
    assert_eq!(t.latest_release().unwrap(), None);
    assert_eq!(
        std::fs::read_to_string(dir.join("gh.log")).unwrap(),
        "auth token\n",
        "gh is asked for the token once, and only for it"
    );
    let asked = fake.seen();
    assert_eq!(asked.len(), 2);
    assert_eq!(
        asked[0].line(),
        "GET /repos/acme/acme-web/releases?per_page=20"
    );
    assert_eq!(
        asked[0].header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    assert_eq!(asked[0].header("user-agent"), Some("industry-millwright"));
}

#[test]
fn a_refused_request_names_the_status_the_path_and_githubs_message() {
    let fake = testing::fake_http::start_with(|_| {
        Answer::new(
            403,
            r#"{"message":"API rate limit exceeded for installation ID 1."}"#,
        )
    });
    let t = TrackerGh::new(
        Gh::new(TOKEN.to_owned()).with_api(&fake.url),
        "acme/acme-web",
    );
    let e = t.latest_release().unwrap_err();
    assert!(
        e.contains("GitHub answered 403 to GET /repos/acme/acme-web/releases?per_page=20: "),
        "{e}"
    );
    assert!(
        e.ends_with(": API rate limit exceeded for installation ID 1."),
        "{e}"
    );
    assert!(!e.contains(TOKEN), "{e}");
}

#[test]
fn nothing_listening_is_an_error_naming_the_request() {
    let t = TrackerGh::new(
        Gh::new(TOKEN.to_owned()).with_api("http://127.0.0.1:9"),
        "acme/acme-web",
    );
    assert!(
        t.latest_release()
            .unwrap_err()
            .contains("GET /repos/acme/acme-web/releases?per_page=20: GitHub could not be reached")
    );
}

#[test]
fn the_tracker_reads_releases_through_rest_and_merges_through_search() {
    let fake = testing::fake_http::start_with(|a| match a.line().as_str() {
        "GET /repos/acme/acme-web/releases?per_page=20" => Answer::new(
            200,
            r#"[{"tag_name":"v2.0.0-rc.1","prerelease":true},{"tag_name":"v1.9.0","draft":true},{"tag_name":"v1.8.0"}]"#,
        ),
        "GET /repos/acme/acme-web/releases/tags/v1.8.0" => {
            Answer::new(200, r#"{"published_at":"2026-11-01T00:00:00Z"}"#)
        }
        "GET /repos/acme/acme-web/issues/5" => Answer::new(200, r#"{"title":"t","body":null}"#),
        _ => Answer::new(
            200,
            r#"{"data":{"search":{"pageInfo":{"hasNextPage":false},"nodes":[{"number":4,"title":"p","closingIssuesReferences":{"nodes":[{"number":2}]}}]}}}"#,
        ),
    });
    let t = TrackerGh::new(
        Gh::new(TOKEN.to_owned()).with_api(&fake.url),
        "acme/acme-web",
    );
    assert_eq!(t.latest_release().unwrap().as_deref(), Some("v1.8.0"));
    assert_eq!(t.published_at("v1.8.0").unwrap(), "2026-11-01T00:00:00Z");
    assert_eq!(t.body(5).unwrap(), "", "no body is an empty one");
    let merged = t.merged_since("2026-11-01T00:00:00Z").unwrap();
    assert_eq!(merged.len(), 1);
    assert_eq!((merged[0].number, merged[0].closes.clone()), (4, vec![2]));
    let search = &fake.seen()[3];
    let body: serde_json::Value = serde_json::from_str(&search.body).unwrap();
    assert_eq!(
        body["variables"]["q"],
        "repo:acme/acme-web is:pr is:merged merged:>=2026-11-01T00:00:00Z"
    );
}

#[test]
fn an_api_root_is_https_or_this_machine() {
    assert_eq!(
        api_root("https://api.github.com/").unwrap(),
        "https://api.github.com"
    );
    assert!(api_root("http://127.0.0.1:8080").is_ok());
    assert!(api_root("http://api.github.com").is_err());
    assert!(api_root("http://127.0.0.1.example.com").is_err());
    assert!(api_root("https://").is_err());
    let gh = Gh::new(TOKEN.to_owned()).with_api("http://api.github.com");
    assert!(gh.operator().unwrap_err().contains("not https://"));
}
