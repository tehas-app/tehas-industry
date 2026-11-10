//! The one GitHub client against a fake GitHub: the installation token is
//! minted once and kept, a narrowed one is not kept, and a REST list is read
//! as the App.

use github_client::{Client, split_repo};
use serde_json::json;

#[path = "../../workshop/tests/fake_github/mod.rs"]
mod fake_github;

const PEM: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");

fn client(fake: &fake_github::Fake) -> Client {
    Client::new("industry-test", 12345, 678, PEM.to_owned()).with_api(&format!("{}/", fake.url))
}

#[tokio::test]
async fn the_token_is_kept_until_near_expiry() {
    let fake = fake_github::start(fake_github::Script::default());
    let c = client(&fake);
    assert_eq!(c.api(), fake.url);
    assert_eq!(c.token().await.unwrap(), fake_github::TOKEN);
    assert_eq!(c.token().await.unwrap(), fake_github::TOKEN);
    assert_eq!(fake.mints(), 1);
    assert_eq!(
        fake.requests(),
        vec!["POST /app/installations/678/access_tokens"]
    );
}

#[tokio::test]
async fn a_token_near_expiry_is_minted_again() {
    let fake = fake_github::start(fake_github::Script {
        expires_at: "2000-01-01T00:00:00Z".into(),
        ..Default::default()
    });
    let c = client(&fake);
    c.token().await.unwrap();
    c.token().await.unwrap();
    assert_eq!(fake.mints(), 2);
}

#[tokio::test]
async fn a_token_with_no_expiry_is_refused() {
    let fake = fake_github::start(fake_github::Script {
        expires_at: "soon".into(),
        ..Default::default()
    });
    let e = client(&fake).token().await.unwrap_err();
    assert!(e.contains("expires"), "{e}");
}

#[tokio::test]
async fn a_narrowed_token_is_not_kept() {
    let fake = fake_github::start(fake_github::Script::default());
    let c = client(&fake);
    let (token, at, expires) = c
        .narrowed_token("acme-web", json!({"contents": "read"}))
        .await
        .unwrap();
    assert_eq!(token, fake_github::TOKEN);
    assert_eq!(at, "2099-01-01T00:00:00Z");
    assert_eq!(Some(expires), github_app::epoch_of(&at));
    c.narrowed_token("acme-web", json!({"contents": "read"}))
        .await
        .unwrap();
    assert_eq!(fake.mints(), 2);
}

#[tokio::test]
async fn debug_holds_no_key_or_token() {
    let fake = fake_github::start(fake_github::Script::default());
    let c = client(&fake);
    c.token().await.unwrap();
    let shown = format!("{c:?}");
    assert!(!shown.contains(fake_github::TOKEN), "{shown}");
    assert!(!shown.contains("PRIVATE KEY"), "{shown}");
}

#[tokio::test]
async fn merged_pulls_keeps_the_merged_ones_since_and_stops_at_older() {
    let pull = |n: u64, updated: &str, merged: Option<&str>| json!({"number": n, "updated_at": updated, "merged_at": merged});
    let fake = fake_github::start(fake_github::Script {
        pulls: vec![
            pull(9, "2026-11-09T10:00:00Z", Some("2026-11-09T09:00:00Z")),
            // Closed without a merge.
            pull(8, "2026-11-09T09:30:00Z", None),
            // Merged before the cursor, updated after it.
            pull(7, "2026-11-09T09:10:00Z", Some("2026-11-01T00:00:00Z")),
            // Merged at the cursor itself: kept.
            pull(6, "2026-11-09T08:00:00Z", Some("2026-11-09T08:00:00Z")),
            // Updated before the cursor: the list stops here.
            pull(5, "2026-11-09T07:59:59Z", Some("2026-11-09T07:59:59Z")),
            pull(4, "2026-11-10T00:00:00Z", Some("2026-11-10T00:00:00Z")),
        ],
        ..fake_github::Script::default()
    });
    // 2026-11-09T08:00:00Z.
    let got = client(&fake)
        .merged_pulls("acme/acme-web", 1_794_211_200)
        .await
        .unwrap();
    let numbers: Vec<u64> = got.iter().filter_map(|p| p["number"].as_u64()).collect();
    assert_eq!(numbers, [9, 6]);
    assert!(
        fake.requests()
            .iter()
            .all(|r| r.starts_with("POST /app/") || r.starts_with("GET ")),
        "{:?}",
        fake.requests()
    );
}

#[tokio::test]
async fn merged_pulls_of_a_bad_repo_ask_nothing() {
    let fake = fake_github::start(fake_github::Script::default());
    assert!(client(&fake).merged_pulls("acme", 0).await.is_err());
    assert!(fake.requests().is_empty());
}

#[test]
fn a_repo_is_owner_and_name() {
    assert_eq!(split_repo("acme/acme-web"), Ok(("acme", "acme-web")));
    for bad in [
        "acme",
        "acme/",
        "/web",
        "a/b/c",
        "acme/..",
        "acme/we b",
        "a?/b",
    ] {
        assert!(split_repo(bad).is_err(), "{bad}");
    }
}
