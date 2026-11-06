mod fake;

use serde_json::json;
use wizard::Secret;
use wizard::issues::Issues;

fn github() -> fake::Fake {
    let g = fake::start();
    g.set(
        "/search/issues",
        200,
        &json!({"items": [
            {"number": 7, "title": "Retry", "state": "open", "body": "ignored"},
        ]}),
    );
    g.set(
        "/repos/acme/app/issues/7",
        200,
        &json!({"title": "Retry", "state": "open", "body": "b", "labels": [{"name": "bug"}],
                "comments": 0}),
    );
    g
}

#[tokio::test]
async fn issues_makes_only_get_requests() {
    let g = github();
    let issues = Issues::at(&g.url);
    let token = Secret::new("app-token");

    let public = issues.search("acme/app", "retry", None).await.unwrap();
    assert_eq!(public["results"][0]["number"], 7);
    let public = issues.get("acme/app", 7, None).await.unwrap();
    assert_eq!(public["title"], "Retry");

    let private = issues
        .search("acme/app", "retry", Some(&token))
        .await
        .unwrap();
    assert_eq!(private["results"][0]["title"], "Retry");
    let private = issues.get("acme/app", 7, Some(&token)).await.unwrap();
    assert_eq!(private["labels"][0], "bug");
    assert_eq!(private["exists"], true);

    let seen = g.seen();
    assert_eq!(seen.len(), 4);
    assert!(seen.iter().all(|s| s.method == "GET"));
}

#[tokio::test]
async fn the_token_goes_only_to_a_private_read() {
    let g = github();
    let issues = Issues::at(&g.url);
    issues.get("acme/app", 7, None).await.unwrap();
    issues
        .get("acme/app", 7, Some(&Secret::new("app-token")))
        .await
        .unwrap();
    let seen = g.seen();
    assert!(!seen[0].headers.contains_key("authorization"));
    assert_eq!(seen[1].headers["authorization"], "Bearer app-token");
}

#[tokio::test]
async fn a_missing_issue_is_an_answer_and_a_bad_repo_is_refused() {
    let g = github();
    let issues = Issues::at(&g.url);
    let token = Secret::new("t");
    let gone = issues.get("acme/app", 99, Some(&token)).await.unwrap();
    assert_eq!(gone["exists"], false);
    for bad in ["acme", "../x", "a/b/c", "a/b?q=1", ""] {
        assert!(issues.get(bad, 1, Some(&token)).await.is_err(), "{bad}");
        assert!(issues.search(bad, "retry", None).await.is_err(), "{bad}");
    }
    assert_eq!(g.seen().len(), 1);
}
