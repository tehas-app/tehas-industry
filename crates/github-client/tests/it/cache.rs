//! The reads the client keeps: served only while young enough and while
//! nothing was written to their repository since, and REST lists asked
//! again with their ETag.

use std::time::{Duration, Instant};

use github_client::cache::{Cache, TAGGED_MAX, repo_of, taggable, usable};
use github_client::limit::Budget;
use github_client::{App, Client, Method};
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
    .with_api(&fake.url)
}

#[test]
fn a_read_is_usable_while_young_and_no_write_came_since() {
    let max = Duration::from_secs(60);
    assert!(usable(Duration::from_secs(0), max, 3, 3));
    assert!(usable(Duration::from_secs(59), max, 3, 3));
    assert!(!usable(Duration::from_secs(60), max, 3, 3));
    assert!(!usable(Duration::from_secs(1), max, 3, 4));
    assert!(!usable(Duration::from_secs(0), Duration::ZERO, 0, 0));
}

#[test]
fn a_write_is_to_the_repository_its_path_names() {
    assert_eq!(
        repo_of("/repos/Acme/Web/issues/3/labels"),
        Some("acme/web".to_owned())
    );
    assert_eq!(repo_of("/repos/acme/web?x=1"), Some("acme/web".to_owned()));
    assert_eq!(repo_of("/repos/acme"), None);
    assert_eq!(repo_of("/app/installations/1/access_tokens"), None);
    assert_eq!(repo_of("/graphql"), None);
}

#[test]
fn a_write_drops_what_was_kept_of_its_repository_alone() {
    let c = Cache::default();
    let max = Duration::from_secs(60);
    let g = c.generation("acme/web");
    c.put("acme/web", "q", "", g, Instant::now(), json!([1]));
    c.put("acme/other", "q", "", 0, Instant::now(), json!([2]));
    assert_eq!(*c.get("Acme/Web", "q", "", max).unwrap().value, json!([1]));
    assert!(c.get("acme/web", "q", "another part", max).is_none());
    c.wrote("acme/web");
    assert!(c.get("acme/web", "q", "", max).is_none());
    assert_eq!(
        *c.get("acme/other", "q", "", max).unwrap().value,
        json!([2])
    );
    // A read that began before a write is kept under the older generation,
    // and never served.
    c.put("acme/web", "q", "", g, Instant::now(), json!([3]));
    assert!(c.get("acme/web", "q", "", max).is_none());
    // Too old for this caller, young enough for another.
    let old = Instant::now() - Duration::from_secs(90);
    c.put("acme/other", "q", "", 0, old, json!([4]));
    assert!(c.get("acme/other", "q", "", max).is_none());
    assert!(
        c.get("acme/other", "q", "", Duration::from_secs(120))
            .is_some()
    );
}

fn types_query() -> serde_json::Value {
    json!({"query": "query($owner: String!, $name: String!) { repository(owner: $owner, name: $name) { issueTypes(first: 25) { nodes { id name } } } }",
           "variables": {"owner": "acme", "name": "acme-web"}})
}

fn asked(fake: &fake_github::Fake) -> usize {
    fake.requests()
        .iter()
        .filter(|r| r.contains("/graphql"))
        .count()
}

#[tokio::test]
async fn a_kept_query_is_served_until_a_write_to_its_repository() {
    let fake = fake_github::start(fake_github::Script {
        options: json!({"repository": {"issueTypes": {"nodes": [{"id": "T1", "name": "Bug"}]}}}),
        ..Default::default()
    });
    let c = client(&fake);
    let max = Duration::from_secs(60);
    let name = "kept types test query";
    let first = c
        .graphql_kept("acme/acme-web", types_query(), name, max)
        .await
        .unwrap();
    assert_eq!(first["repository"]["issueTypes"]["nodes"][0]["name"], "Bug");
    // The cost this client asked for is not the caller's.
    assert!(first.get("rateLimit").is_none());
    let again = c
        .graphql_kept("acme/acme-web", types_query(), name, max)
        .await
        .unwrap();
    assert_eq!(again, first);
    assert_eq!(asked(&fake), 1);
    // A write to another repository leaves it kept.
    let _ = c
        .call(
            &c.token_for("acme/acme-web", None).await.unwrap(),
            Method::POST,
            "/repos/acme/elsewhere/issues/1/labels",
            Some(json!({"labels": ["epic"]})),
            &[200],
            "a label",
        )
        .await;
    c.graphql_kept("acme/acme-web", types_query(), name, max)
        .await
        .unwrap();
    assert_eq!(asked(&fake), 1);
    // A write to its own drops it.
    let _ = c
        .call(
            &c.token_for("acme/acme-web", None).await.unwrap(),
            Method::POST,
            "/repos/acme/acme-web/issues/1/labels",
            Some(json!({"labels": ["epic"]})),
            &[200],
            "a label",
        )
        .await;
    c.graphql_kept("acme/acme-web", types_query(), name, max)
        .await
        .unwrap();
    assert_eq!(asked(&fake), 2);
    // So does a mutation on it.
    let _ = c
        .mutation(
            "acme/acme-web",
            json!({"query": "mutation { addBlockedBy(input: {}) { issue { number } } }"}),
            "a link",
        )
        .await;
    c.graphql_kept("acme/acme-web", types_query(), name, max)
        .await
        .unwrap();
    assert_eq!(asked(&fake), 4, "the mutation and the read again");
    let usage = github_client::usage("acme", Budget::Graphql);
    assert_eq!(usage[name].hits, 2);
    assert_eq!(usage[name].calls, 3);
}

#[tokio::test]
async fn a_list_is_asked_again_with_its_etag_and_a_304_costs_nothing() {
    let fake = fake_github::start(fake_github::Script {
        pulls: vec![json!({"number": 1, "updated_at": "2027-01-01T00:00:00Z"})],
        ..Default::default()
    });
    let c = client(&fake);
    let first = "/repos/acme/acme-web/pulls?state=closed&sort=updated&etag-test=1";
    let one = c.list("acme/acme-web", first, "list").await.unwrap();
    assert_eq!(fake.not_modified(), 0);
    let two = c.list("acme/acme-web", first, "list").await.unwrap();
    assert_eq!(two, one);
    assert_eq!(fake.not_modified(), 1);
    let usage = github_client::usage("acme", Budget::Rest);
    let u = usage["GET /repos/:repo/pulls"];
    assert!(u.hits >= 1, "{u:?}");
}

#[test]
fn a_list_whose_since_moves_is_not_asked_with_an_etag() {
    assert!(taggable(
        "https://api.github.com/repos/o/r/tags?&per_page=100&page=1"
    ));
    assert!(taggable("/repos/o/r/milestones?state=all&per_page=100"));
    assert!(!taggable(
        "/repos/o/r/issues?state=closed&since=2027-01-15T08:00:00Z&per_page=100"
    ));
    assert!(!taggable("/repos/o/r/issues?since=x"));
    // A word that only ends in it is no `since`.
    assert!(taggable("/repos/o/r/issues?nosince=x"));
}

#[test]
fn past_the_most_kept_the_oldest_etag_goes() {
    let c = Cache::default();
    for n in 0..=TAGGED_MAX {
        c.put_tag(&format!("k{n}"), "\"t\"", bytes::Bytes::from_static(b"[]"));
    }
    assert_eq!(c.tags(), TAGGED_MAX);
    assert!(c.tag("k0").is_none());
    assert!(c.tag("k1").is_some());
    assert!(c.tag(&format!("k{TAGGED_MAX}")).is_some());
    // Kept again, an answer is the newest.
    c.put_tag("k1", "\"u\"", bytes::Bytes::from_static(b"[]"));
    c.put_tag("another", "\"t\"", bytes::Bytes::from_static(b"[]"));
    assert!(c.tag("k1").is_some());
    assert!(c.tag("k2").is_none());
}

#[tokio::test]
async fn a_read_that_began_while_a_write_was_out_is_not_served_after_it() {
    let fake = fake_github::start(fake_github::Script {
        options: json!({"repository": {"issueTypes": {"nodes": [{"id": "T1", "name": "Bug"}]}}}),
        // Long enough that the read below ends while the write is out, on
        // a machine with more work than cores; the test waits it once.
        write_delay_ms: 3000,
        ..Default::default()
    });
    let c = std::sync::Arc::new(client(&fake));
    let token = c.token_for("acme/acme-web", None).await.unwrap();
    let max = Duration::from_secs(60);
    let name = "overlap types test query";
    let writer = {
        let c = std::sync::Arc::clone(&c);
        tokio::spawn(async move {
            c.call(
                &token,
                Method::POST,
                "/repos/acme/acme-web/issues/1/labels",
                Some(json!({"labels": ["epic"]})),
                &[200],
                "a label",
            )
            .await
        })
    };
    // The write is out: a read now may see the repository before it.
    while !fake.requests().iter().any(|r| r.contains("/labels")) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    c.graphql_kept("acme/acme-web", types_query(), name, max)
        .await
        .unwrap();
    assert!(
        !writer.is_finished(),
        "the read ended after the write came back, so this run checked nothing"
    );
    writer.await.unwrap().unwrap();
    c.graphql_kept("acme/acme-web", types_query(), name, max)
        .await
        .unwrap();
    assert_eq!(asked(&fake), 2, "read again after the write came back");
}
