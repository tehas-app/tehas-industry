//! The one GitHub client against a fake GitHub: the installation is looked
//! up once per owner, a token is minted once per owner and scope and kept,
//! and a REST list is read as the App.

use std::collections::BTreeMap;

use github_client::{App, Client, Scope, split_repo};
use serde_json::json;

use testing::fake_github;

const PEM: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");

fn client(fake: &fake_github::Fake) -> Client {
    Client::new(
        "industry-test",
        App {
            id: 12345,
            pem: PEM.to_owned(),
        },
    )
    .with_api(&format!("{}/", fake.url))
}

fn read() -> BTreeMap<String, String> {
    [("contents".to_owned(), "read".to_owned())].into()
}

#[tokio::test]
async fn the_token_is_kept_until_near_expiry() {
    let fake = fake_github::start(fake_github::Script::default());
    let c = client(&fake);
    assert_eq!(c.api(), fake.url);
    assert_eq!(
        c.token_for("acme/web", None).await.unwrap(),
        fake_github::TOKEN
    );
    assert_eq!(
        c.token_for("acme/other", None).await.unwrap(),
        fake_github::TOKEN
    );
    assert_eq!(fake.mints(), 1);
    assert_eq!(
        fake.requests(),
        vec![
            "GET /repos/acme/web/installation",
            "POST /app/installations/77/access_tokens"
        ]
    );
}

#[tokio::test]
async fn each_owner_has_its_installation_and_each_scope_its_token() {
    let fake = fake_github::start(fake_github::Script::default());
    let c = client(&fake);
    c.token_for("acme/web", None).await.unwrap();
    c.token_for("other-owner/web", None).await.unwrap();
    c.token_for("acme/web", Some(&Scope::read(&["web".to_owned()])))
        .await
        .unwrap();
    assert_eq!(fake.mints(), 3);
    assert_eq!(
        fake.requests()
            .iter()
            .filter(|r| r.ends_with("/installation"))
            .count(),
        2
    );
}

#[tokio::test]
async fn a_repository_the_app_is_not_on_is_said() {
    let fake = fake_github::start(fake_github::Script::default());
    let c = client(&fake);
    let e = c
        .token_for("acme/web", Some(&Scope::read(&["uninstalled".to_owned()])))
        .await
        .unwrap_err();
    assert!(e.contains("not installed"), "{e}");
    let e = c.token_for("nobody/web", None).await.unwrap_err();
    assert!(e.contains("installation on nobody"), "{e}");
}

#[tokio::test]
async fn the_login_is_the_apps_slug() {
    let fake = fake_github::start(fake_github::Script::default());
    assert_eq!(client(&fake).login().await.unwrap(), "acme-industry[bot]");
}

#[tokio::test]
async fn a_token_near_expiry_is_minted_again() {
    let fake = fake_github::start(fake_github::Script {
        expires_at: "2000-01-01T00:00:00Z".into(),
        ..Default::default()
    });
    let c = client(&fake);
    c.token_for("acme/web", None).await.unwrap();
    c.token_for("acme/web", None).await.unwrap();
    assert_eq!(fake.mints(), 2);
}

#[tokio::test]
async fn a_token_with_no_expiry_is_refused() {
    let fake = fake_github::start(fake_github::Script {
        expires_at: "soon".into(),
        ..Default::default()
    });
    let e = client(&fake).token_for("acme/web", None).await.unwrap_err();
    assert!(e.contains("expires"), "{e}");
}

#[tokio::test]
async fn a_narrowed_token_names_one_repository() {
    let fake = fake_github::start(fake_github::Script::default());
    let c = client(&fake);
    let t = c.narrowed_token("acme/acme-web", read()).await.unwrap();
    assert_eq!(t.value, fake_github::TOKEN);
    assert_eq!(t.at, "2099-01-01T00:00:00Z");
    assert_eq!(Some(t.expires), github_client::app::epoch_of(&t.at));
    assert!(!format!("{t:?}").contains(fake_github::TOKEN));
    c.narrowed_token("acme/acme-web", read()).await.unwrap();
    assert_eq!(fake.mints(), 1);
    assert!(c.narrowed_token("acme", read()).await.is_err());
}

#[tokio::test]
async fn debug_holds_no_key_or_token() {
    let fake = fake_github::start(fake_github::Script::default());
    let c = client(&fake);
    c.token_for("acme/web", None).await.unwrap();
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
        .unwrap()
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
async fn merged_pulls_past_their_pages_are_none() {
    let pull = json!({"number": 1, "updated_at": "2026-11-10T00:00:00Z",
                      "merged_at": "2026-11-10T00:00:00Z"});
    let pages = usize::try_from(github_client::MERGED_PAGES_MAX).unwrap();
    let fake = fake_github::start(fake_github::Script {
        pulls: vec![pull; pages * 100],
        ..fake_github::Script::default()
    });
    let got = client(&fake)
        .merged_pulls("acme/acme-web", 0)
        .await
        .unwrap();
    assert!(got.is_none());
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

#[tokio::test]
async fn an_agent_client_reads_with_the_scoped_token_and_a_plain_one_does_not() {
    let fake = fake_github::start(fake_github::Script::default());
    let agent = client(&fake).as_agent(&["acme/acme-web".to_owned()]);
    agent.merged_pulls("acme/acme-web", 0).await.unwrap();
    let plain = client(&fake);
    plain.merged_pulls("acme/acme-web", 0).await.unwrap();
    let bodies = fake.record.lock().unwrap().mint_bodies.clone();
    let want = Scope::agents(&["acme-web".to_owned()]).json();
    assert_eq!(bodies, [(77, want), (77, serde_json::Value::Null)]);
}

#[test]
fn agent_scope_names_the_repositories_of_the_owner() {
    let repos = [
        "acme/acme-web".to_owned(),
        "other-owner/x".to_owned(),
        "acme/acme-api".to_owned(),
        "acme/acme-web".to_owned(),
    ];
    assert_eq!(
        github_client::agent_scope(&repos, "acme").json(),
        Scope::agents(&["acme-api".to_owned(), "acme-web".to_owned()]).json()
    );
}

#[tokio::test]
async fn forget_drops_only_the_owner_s_installation_and_tokens() {
    let fake = fake_github::start(fake_github::Script::default());
    let c = client(&fake);
    c.token_for("acme/web", None).await.unwrap();
    c.token_for("other/web", None).await.unwrap();
    assert_eq!(fake.mints(), 2);
    c.forget("acme/web");
    c.token_for("other/web", None).await.unwrap();
    assert_eq!(fake.mints(), 2, "another owner's token is kept");
    c.token_for("acme/web", None).await.unwrap();
    assert_eq!(
        fake.mints(),
        3,
        "the forgotten owner's token is minted again"
    );
    let lookups = fake
        .requests()
        .iter()
        .filter(|r| r.as_str() == "GET /repos/acme/web/installation")
        .count();
    assert_eq!(lookups, 2, "and its installation looked up again");
    c.forget("not-a-repo");
}

#[test]
fn a_validation_refusal_is_for_good_and_the_rest_is_not() {
    use github_client::refusal;
    let cycle = json!({"data": {"addBlockedBy": null}, "errors": [{"type": "UNPROCESSABLE",
        "message": "Validation failed: this dependency would create a cycle"}]});
    assert!(refusal(200, &cycle));
    assert!(refusal(
        200,
        &json!({"errors": [{"message": "Validation failed: Issue is already blocked"}]})
    ));
    // GitHub's own answer to a link that would make a cycle, word for word,
    // as a live factory got it: the phrase comes after GitHub's own words and
    // the error names no type.
    assert!(refusal(
        200,
        &json!({"data": {"addBlockedBy": null}, "errors": [{"message": "An error occurred while adding the blocking issue to the issue. Validation failed: this dependency would create a cycle where the target is already blocked by the source"}]})
    ));
    assert!(refusal(422, &serde_json::Value::Null));
    for (status, body) in [
        (
            200,
            json!({"errors": [{"type": "RATE_LIMITED", "message": "API rate limit exceeded"}]}),
        ),
        (200, json!({"errors": [{"message": "not allowed"}]})),
        (
            200,
            json!({"errors": [{"type": "UNPROCESSABLE", "message": "x"},
                                 {"type": "RATE_LIMITED", "message": "y"}]}),
        ),
        (200, json!({"errors": []})),
        (200, json!({"data": {}})),
        (502, cycle.clone()),
        (500, json!({})),
        (403, json!({"message": "API rate limit exceeded"})),
    ] {
        assert!(!refusal(status, &body), "{status} {body}");
    }
}

#[tokio::test]
async fn a_query_goes_out_with_its_cost_asked_and_is_counted_by_name() {
    let fake = fake_github::start(fake_github::Script::default());
    let c = client(&fake);
    let q = json!({"query": "query { viewer { login } }"});
    let _ = c.graphql("acme/web", q, "count test query").await;
    let m = json!({"query": "mutation { x { y } }"});
    let _ = c.graphql("acme/web", m, "count test mutation").await;
    let sent = fake.graphql();
    assert_eq!(
        sent[0]["query"],
        "query { rateLimit { cost remaining resetAt } viewer { login } }"
    );
    let usage = github_client::usage("acme", github_client::limit::Budget::Graphql);
    // The fake gives no cost, so the query counts as 1.
    assert_eq!(
        usage["count test query"],
        github_client::meter::Use {
            calls: 1,
            points: 1,
            hits: 0
        }
    );
    assert_eq!(usage["count test mutation"].calls, 1);
}
