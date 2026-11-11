//! One repository read with a token: a path read whole, and its tarball,
//! which GitHub redirects to a storage that never gets the token.

use github_client::Http;
use github_client::repo::Repo;
use testing::fake_http::{self, Answer, Fake};

const COMMIT: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";
const TOKEN: &str = "ghs_repo_token";

fn storage() -> Fake {
    fake_http::start_with(|s| match s.path.as_str() {
        "/tarball" => Answer::bytes(200, vec![0x1f, 0x8b, 0, 1]),
        _ => Answer::new(404, ""),
    })
}

fn api(storage: &Fake) -> Fake {
    let to = format!("{}/tarball", storage.url);
    fake_http::start_with(move |s| match s.path.as_str() {
        "/repos/acme/skills/git/ref/tags/v1" => Answer::new(200, r#"{"object":{}}"#),
        p if p == format!("/repos/acme/skills/tarball/{COMMIT}") => {
            Answer::new(302, "").with_header("location", &to)
        }
        _ => Answer::new(404, ""),
    })
}

fn repo<'a>(http: &'a Http, api: &'a str, token: Option<&'a str>) -> Repo<'a> {
    Repo {
        http,
        api,
        repo: "acme/skills",
        token,
    }
}

#[tokio::test]
async fn a_path_is_read_with_the_token_and_its_status_kept() {
    let store = storage();
    let api = api(&store);
    let http = Http::new("industry-test");
    let r = repo(&http, &api.url, Some(TOKEN));
    let (status, body) = r.get("/git/ref/tags/v1", "the tag").await.unwrap();
    assert_eq!((status, &body[..]), (200, &br#"{"object":{}}"#[..]));
    assert_eq!(r.get("/nope", "nothing").await.unwrap().0, 404);
    assert!(
        api.seen()
            .iter()
            .all(|s| { s.header("authorization") == Some(format!("Bearer {TOKEN}").as_str()) })
    );
}

#[tokio::test]
async fn the_tarball_comes_from_the_storage_without_the_token() {
    let store = storage();
    let api = api(&store);
    let dir = testing::TestDir::new("github-client-repo");
    let http = Http::new("industry-test");
    let to = dir.join("skills.tar.gz");
    let n = repo(&http, &api.url, Some(TOKEN))
        .tarball(COMMIT, &to)
        .await
        .unwrap();
    assert_eq!(n, 4);
    assert_eq!(std::fs::read(&to).unwrap(), [0x1f, 0x8b, 0, 1]);
    assert_eq!(
        api.seen()[0].header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    assert_eq!(store.seen()[0].header("authorization"), None);
}

#[tokio::test]
async fn a_commit_that_is_no_commit_asks_nothing() {
    let store = storage();
    let api = api(&store);
    let dir = testing::TestDir::new("github-client-repo");
    let http = Http::new("industry-test");
    let r = repo(&http, &api.url, None);
    for bad in ["", "../../x", "v1.0.0"] {
        assert!(r.tarball(bad, &dir.join("t")).await.is_err(), "{bad}");
    }
    assert!(api.seen().is_empty());
}
