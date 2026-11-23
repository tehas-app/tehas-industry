//! The App's client against a fake GitHub whose installation budget is spent:
//! once GitHub says so, the client asks nothing more on that budget until the
//! reset GitHub gave, and fails at once with a reason that says until when.

use std::time::Duration;

use github_client::limit;
use github_client::{App, Client};
use serde_json::json;

use testing::fake_github::{self, Limited};

const PEM: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");
const PULLS: &str = "/repos/acme/acme-web/pulls?state=closed&sort=updated";

fn client(fake: &fake_github::Fake) -> Client {
    Client::new(
        "industry-test",
        App {
            id: 12345,
            pem: PEM.to_owned(),
        },
    )
    .with_api(&fake.url)
}

fn asked(fake: &fake_github::Fake, what: &str) -> usize {
    fake.requests().iter().filter(|r| r.contains(what)).count()
}

/// Waits until the clock is past `reset`, the seconds GitHub's reset names.
async fn past(reset: i64) {
    while net::now() <= reset {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn query() -> serde_json::Value {
    json!({"query": "query { viewer { login } }"})
}

#[tokio::test]
async fn a_spent_rest_budget_holds_rest_calls_until_the_reset() {
    // Six seconds: the calls before the reset must all land inside the hold,
    // even on a machine with more work than cores.
    let reset = net::now() + 6;
    let fake = fake_github::start(fake_github::Script {
        limited: Some(Limited {
            graphql: false,
            reset,
        }),
        ..Default::default()
    });
    let c = client(&fake);

    let why = c.list("acme/acme-web", PULLS, "list").await.unwrap_err();
    assert!(limit::is_spent(&why), "{why}");
    assert!(why.ends_with(" UTC"), "{why}");
    assert_eq!(asked(&fake, "/pulls?"), 1);

    // Held: no request goes out.
    let again = c.list("acme/acme-web", PULLS, "list").await.unwrap_err();
    assert!(limit::is_spent(&again), "{again}");
    assert_eq!(asked(&fake, "/pulls?"), 1, "{:?}", fake.requests());

    // GraphQL has a budget of its own and still asks.
    let _ = c.graphql("acme/acme-web", query(), "viewer query").await;
    assert_eq!(asked(&fake, "/graphql"), 1);

    // A person's token has a budget of its own too.
    let _ = c
        .ask(
            github_client::Method::GET,
            &format!("{}/user", fake.url),
            fake_github::USER_TOKEN,
            None,
        )
        .await
        .unwrap();

    // After the reset, the calls go out again.
    fake.with(|s| fake_github::Script { limited: None, ..s });
    past(reset).await;
    c.list("acme/acme-web", PULLS, "list").await.unwrap();
    assert_eq!(asked(&fake, "/pulls?"), 2);
}

#[tokio::test]
async fn a_rate_limited_graphql_answer_holds_graphql_until_the_reset() {
    // Six seconds: the calls before the reset must all land inside the hold,
    // even on a machine with more work than cores.
    let reset = net::now() + 6;
    let fake = fake_github::start(fake_github::Script {
        limited: Some(Limited {
            graphql: true,
            reset,
        }),
        ..Default::default()
    });
    let c = client(&fake);

    let why = c
        .graphql("acme/acme-web", query(), "viewer query")
        .await
        .unwrap_err();
    assert!(limit::is_spent(&why), "{why}");
    assert!(why.starts_with("the viewer query: "), "{why}");
    let why = c
        .graphql("acme/acme-web", query(), "viewer query")
        .await
        .unwrap_err();
    assert!(limit::is_spent(&why), "{why}");
    assert_eq!(asked(&fake, "/graphql"), 1, "{:?}", fake.requests());

    // REST still asks.
    c.list("acme/acme-web", PULLS, "list").await.unwrap();

    fake.with(|s| fake_github::Script { limited: None, ..s });
    past(reset).await;
    let _ = c.graphql("acme/acme-web", query(), "viewer query").await;
    assert_eq!(asked(&fake, "/graphql"), 2);
}
