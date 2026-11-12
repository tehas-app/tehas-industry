//! A repository's releases against two fakes: GitHub's API, and the storage
//! it redirects a file to. The token goes to the API alone.

use github_client::Http;
use github_client::download::Download;
use github_client::releases::Releases;
use serde_json::json;
use testing::fake_http::{self, Answer, Fake};

const REPO: &str = "acme/tool";
const TOKEN: &str = "ghs_release_token";

/// The API with the release v1.2.0 carrying `tool.tar.gz` and its hash, each
/// redirected to `storage`.
fn api(storage: &Fake) -> Fake {
    let to = storage.url.clone();
    fake_http::start_with(move |s| match s.path.as_str() {
        "/repos/acme/tool/releases/latest" => Answer::new(200, r#"{"tag_name":"v1.2.0"}"#),
        "/repos/acme/tool/releases/tags/v1.2.0" => Answer::new(
            200,
            json!({"tag_name": "v1.2.0", "assets": [
                {"id": 11, "name": "tool.tar.gz", "url": "https://elsewhere.test/11"},
                {"id": 12, "name": "tool.tar.gz.sha256"},
            ]})
            .to_string(),
        ),
        "/repos/acme/tool/releases/assets/11" | "/repos/acme/tool/releases/assets/12" => {
            let id = s.path.rsplit('/').next().unwrap_or_default();
            Answer::new(302, "").with_header("location", &format!("{to}/file/{id}?sig=x"))
        }
        _ => Answer::new(404, ""),
    })
}

fn storage() -> Fake {
    fake_http::start_with(|s| match s.path.as_str() {
        "/file/11" => Answer::new(200, "the tarball"),
        "/file/12" => Answer::new(200, "the hash"),
        _ => Answer::new(404, ""),
    })
}

fn names(n: &[&str]) -> Vec<String> {
    n.iter().map(|s| (*s).to_owned()).collect()
}

#[tokio::test]
async fn the_latest_tag_is_read_with_the_token() {
    let store = storage();
    let api = api(&store);
    let http = Http::new("industry-test");
    let r = Releases {
        http: &http,
        api: &api.url,
        repo: REPO,
        token: Some(TOKEN),
    };
    assert_eq!(r.latest().await.unwrap(), "v1.2.0");
    let seen = api.seen();
    assert_eq!(
        seen[0].header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
}

#[tokio::test]
async fn files_follow_the_redirect_and_the_token_stays_with_the_api() {
    let store = storage();
    let api = api(&store);
    let dir = testing::TestDir::new("github-client-release");
    let http = Http::new("industry-test");
    let r = Releases {
        http: &http,
        api: &api.url,
        repo: REPO,
        token: Some(TOKEN),
    };
    r.download(
        "v1.2.0",
        &names(&["tool.tar.gz", "tool.tar.gz.sha256"]),
        &dir.join("d"),
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("d/tool.tar.gz")).unwrap(),
        "the tarball"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("d/tool.tar.gz.sha256")).unwrap(),
        "the hash"
    );
    assert!(!dir.join("d/tool.tar.gz.part").exists());
    let asked: Vec<_> = api.seen();
    let asset = asked
        .iter()
        .find(|s| s.path == "/repos/acme/tool/releases/assets/11")
        .expect("the asset is asked of the API, not of the answer's url");
    assert_eq!(asset.header("accept"), Some("application/octet-stream"));
    assert_eq!(
        asset.header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    let stored = store.seen();
    assert_eq!(stored.len(), 2, "{}", store.lines());
    assert!(
        stored.iter().all(|s| s.header("authorization").is_none()),
        "no token goes to the storage host"
    );
    assert_eq!(stored[0].query, "sig=x");
}

#[tokio::test]
async fn a_file_the_release_lacks_stops_before_any_download() {
    let store = storage();
    let api = api(&store);
    let dir = testing::TestDir::new("github-client-release");
    let http = Http::new("industry-test");
    let r = Releases {
        http: &http,
        api: &api.url,
        repo: REPO,
        token: None,
    };
    let e = r
        .download(
            "v1.2.0",
            &names(&["tool.tar.gz", "tool.minisig"]),
            &dir.join("d"),
        )
        .await
        .unwrap_err();
    assert_eq!(e, "the release v1.2.0 has no tool.minisig");
    assert!(store.seen().is_empty());
    assert!(!dir.join("d").exists());
}

#[tokio::test]
async fn a_tag_with_no_release_is_named() {
    let store = storage();
    let api = api(&store);
    let dir = testing::TestDir::new("github-client-release");
    let http = Http::new("industry-test");
    let r = Releases {
        http: &http,
        api: &api.url,
        repo: REPO,
        token: None,
    };
    let e = r
        .download("v9.9.9", &names(&["tool.tar.gz"]), &dir.join("d"))
        .await
        .unwrap_err();
    assert_eq!(e, "acme/tool has no release v9.9.9");
}

#[tokio::test]
async fn a_name_that_leaves_the_directory_is_refused() {
    let store = storage();
    let api = api(&store);
    let dir = testing::TestDir::new("github-client-release");
    let http = Http::new("industry-test");
    let r = Releases {
        http: &http,
        api: &api.url,
        repo: REPO,
        token: None,
    };
    let e = r
        .download("v1.2.0", &names(&["../tool.tar.gz"]), &dir.join("d"))
        .await
        .unwrap_err();
    assert!(e.contains("is not a file name"), "{e}");
}

#[tokio::test]
async fn a_failed_download_leaves_no_file() {
    let store = fake_http::start_with(|_| Answer::new(500, ""));
    let dir = testing::TestDir::new("github-client-release");
    let http = Http::new("industry-test");
    let url = format!("{}/x", store.url);
    let e = http
        .download(
            &Download {
                url: &url,
                accept: "application/octet-stream",
                token: Some(TOKEN),
                what: "the file",
            },
            &dir.join("f"),
        )
        .await
        .unwrap_err();
    assert_eq!(e, "the file: GitHub answered 500");
    assert!(!dir.join("f").exists());
    assert!(!dir.join("f.part").exists());
}

#[tokio::test]
async fn a_redirect_loop_ends() {
    let looping = fake_http::start_with(|_| Answer::new(302, "").with_header("location", "/again"));
    let dir = testing::TestDir::new("github-client-release");
    let http = Http::new("industry-test");
    let url = format!("{}/x", looping.url);
    let e = http
        .download(
            &Download {
                url: &url,
                accept: "application/octet-stream",
                token: Some(TOKEN),
                what: "the file",
            },
            &dir.join("f"),
        )
        .await
        .unwrap_err();
    assert_eq!(e, "the file: more than 5 redirects");
    // The same origin keeps the token through each redirect.
    assert!(
        looping
            .seen()
            .iter()
            .all(|s| s.header("authorization").is_some())
    );
}

#[tokio::test]
async fn a_releases_files_are_named_without_a_download() {
    let store = storage();
    let api = api(&store);
    let http = Http::new("industry-test");
    let r = Releases {
        http: &http,
        api: &api.url,
        repo: REPO,
        token: Some(TOKEN),
    };
    assert_eq!(
        r.files("v1.2.0").await.unwrap(),
        names(&["tool.tar.gz", "tool.tar.gz.sha256"])
    );
    assert!(
        r.files("v9.9.9")
            .await
            .unwrap_err()
            .contains("no release v9.9.9")
    );
    assert!(store.seen().is_empty());
}

#[tokio::test]
async fn a_tag_with_no_release_is_none_and_a_refusal_is_a_reason() {
    let store = storage();
    let api = api(&store);
    let http = Http::new("industry-test");
    let r = Releases {
        http: &http,
        api: &api.url,
        repo: REPO,
        token: None,
    };
    assert_eq!(
        r.files_if_any("v1.2.0").await.unwrap(),
        Some(names(&["tool.tar.gz", "tool.tar.gz.sha256"]))
    );
    assert_eq!(r.files_if_any("v9.9.9").await.unwrap(), None);
    let refusing = fake_http::start_with(|_| Answer::new(403, ""));
    let r = Releases {
        http: &http,
        api: &refusing.url,
        repo: REPO,
        token: None,
    };
    let e = r.files_if_any("v1.2.0").await.unwrap_err();
    assert!(e.contains("403"), "{e}");
    assert!(
        api.seen()
            .iter()
            .chain(refusing.seen().iter())
            .all(|s| s.header("authorization").is_none())
    );
}
