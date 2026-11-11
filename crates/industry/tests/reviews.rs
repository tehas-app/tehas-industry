//! A factory's pull requests awaiting review, counted against its `wip`:
//! the count from GitHub's answer, and when a count is stale.

use industry::reviews::{PAGE_MAX, Read, STALE_AFTER, count, fresh, query};
use serde_json::{Value, json};

const APP: &str = "acme-industry[bot]";

/// An open pull request from `branch` by `author`, with its own labels and
/// those of the issue it closes.
fn pull(branch: &str, author: &str, own: &[&str], issue: Option<(u64, &[&str])>) -> Value {
    let names =
        |l: &[&str]| json!({"nodes": l.iter().map(|n| json!({"name": n})).collect::<Vec<_>>()});
    let closes: Vec<Value> = issue
        .map(|(n, l)| json!({"number": n, "labels": names(l)}))
        .into_iter()
        .collect();
    json!({
        "number": 1,
        "headRefName": branch,
        "author": {"login": author},
        "labels": names(own),
        "closingIssuesReferences": {"nodes": closes},
    })
}

fn data(pulls: Vec<Value>) -> Value {
    json!({"repository": {"pullRequests": {"totalCount": pulls.len(), "nodes": pulls}}})
}

#[test]
fn the_factory_s_pull_requests_waiting_on_a_person_are_counted() {
    let pulls = vec![
        // Done, waiting for a review and a merge.
        pull(
            "feature/issue-1",
            "acme-industry",
            &["tehas:awaiting-merge"],
            Some((1, &[])),
        ),
        // Stopped, and a person is needed: on the issue.
        pull(
            "feature/issue-2",
            "acme-industry",
            &[],
            Some((2, &["needs-human-attention"])),
        ),
        // A cycle works on it: a running cycle, not a review.
        pull(
            "feature/issue-3",
            "acme-industry",
            &["tehas:awaiting-merge"],
            Some((3, &["tehas:running"])),
        ),
        // A refresh works on it.
        pull(
            "feature/issue-4",
            "acme-industry",
            &["tehas:awaiting-merge", "tehas:refreshing"],
            Some((4, &[])),
        ),
        // A person's own pull request, and one not from a cycle's branch.
        pull(
            "feature/issue-5",
            "someone",
            &["tehas:awaiting-merge"],
            Some((5, &[])),
        ),
        pull(
            "fix/thing",
            "acme-industry",
            &["tehas:awaiting-merge"],
            None,
        ),
        // Open with no word yet.
        pull("feature/issue-6", "acme-industry", &[], Some((6, &[]))),
        // The issue's labels count only for the issue its branch names.
        pull(
            "feature/issue-7",
            "acme-industry",
            &[],
            Some((8, &["needs-human-attention"])),
        ),
    ];
    assert_eq!(count(&data(pulls), APP), Ok(2));
}

#[test]
fn more_than_one_page_is_no_count() {
    let mut d = data(Vec::new());
    d["repository"]["pullRequests"]["totalCount"] = json!(PAGE_MAX + 1);
    assert!(count(&d, APP).unwrap_err().contains("more than one page"));
    assert!(count(&json!({"repository": null}), APP).is_err());
    assert!(count(&json!({"repository": {"pullRequests": {}}}), APP).is_err());
}

#[test]
fn the_query_names_the_repository_in_its_variables() {
    let q = query("acme/web").unwrap();
    assert_eq!(q["variables"], json!({"owner": "acme", "name": "web"}));
    assert!(
        q["query"]
            .as_str()
            .unwrap()
            .contains("pullRequests(states: OPEN")
    );
    assert!(query("not-a-repo").is_err());
}

#[test]
fn a_count_is_fresh_until_it_is_stale() {
    let at = 1_000_000;
    let ok = Read { at, count: Ok(3) };
    assert_eq!(fresh(Some(&ok), at), Some(3));
    assert_eq!(fresh(Some(&ok), at + STALE_AFTER), Some(3));
    assert_eq!(fresh(Some(&ok), at + STALE_AFTER + 1), None);
    assert_eq!(fresh(Some(&ok), at - 1), None, "a read from the future");
    assert_eq!(
        fresh(
            Some(&Read {
                at,
                count: Err("x".into())
            }),
            at
        ),
        None
    );
    assert_eq!(fresh(None, at), None);
}

const KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");

fn reader(fake: &testing::fake_github::Fake) -> industry::reviews::Reader {
    let app = github_client::App {
        id: 12345,
        pem: KEY.to_owned(),
    };
    industry::reviews::Reader::new(
        github_client::Client::new(industry::github::AGENT, app).with_api(&fake.url),
    )
}

/// Settings with one factory on `acme/acme-web`, with a `wip` when given.
fn settings_with(wip: Option<u32>) -> settings::Settings {
    let dir = testing::TestDir::new("reviews");
    let put = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    put(
        "industry.toml",
        "[github]\napp_id = 1\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\n\
         platform = \"git@github.com:acme/tehas.git\"\n\n[pool.main]\nceiling = 2\n\n\
         [size.small]\ncpus = 2\nmemory_gib = 4\nconcurrency = 1\n",
    );
    let wip = wip.map(|n| format!("wip = {n}\n")).unwrap_or_default();
    put(
        "factories/web/factory.toml",
        &format!("tag = \"v0.8.0\"\npool = \"main\"\nsize = \"small\"\n{wip}"),
    );
    put(
        "factories/web/instance.env",
        "TEHAS_REPO=acme/acme-web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
         PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n",
    );
    put(
        "factories/web/models.json",
        r#"{"providers":{"local":{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#,
    );
    settings::load(&dir).unwrap()
}

#[tokio::test]
async fn the_reader_asks_github_as_the_app_and_counts() {
    let answer = json!({"data": data(vec![
        pull("feature/issue-1", "acme-industry", &["tehas:awaiting-merge"], Some((1, &[]))),
        pull("feature/issue-2", "acme-industry", &[], Some((2, &[]))),
    ])});
    let fake = testing::fake_github::start(testing::fake_github::Script {
        pages: vec![answer],
        ..Default::default()
    });
    let s = settings_with(Some(3));
    let mut reads = std::collections::BTreeMap::new();
    let mut r = reader(&fake);
    r.read(&s, &mut reads, 1_000).await;
    assert_eq!(
        reads["web"],
        Read {
            at: 1_000,
            count: Ok(1)
        }
    );
    let asked = fake.graphql();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0]["variables"],
        json!({"owner": "acme", "name": "acme-web"})
    );

    // Not due again yet: nothing is asked.
    r.read(&s, &mut reads, 1_030).await;
    assert_eq!(fake.graphql().len(), 1);
}

#[tokio::test]
async fn a_factory_without_a_wip_is_never_asked_about() {
    let fake = testing::fake_github::start(testing::fake_github::Script::default());
    let s = settings_with(None);
    let mut reads = std::collections::BTreeMap::new();
    reader(&fake).read(&s, &mut reads, 1_000).await;
    assert!(reads.is_empty());
    assert!(fake.requests().is_empty(), "{:?}", fake.requests());
}
