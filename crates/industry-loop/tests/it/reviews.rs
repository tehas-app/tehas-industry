//! A factory's pull requests awaiting review, counted against its `wip`:
//! the count from GitHub's answer, and when a count is stale.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use industry_loop::control::refresh::{Closing, Mergeable, Pull};
use industry_loop::reviews::{
    EVERY, PAGE_MAX, PULLS_MAX, Read, STALE_AFTER, bodies, bodies_query, count, fresh, joined,
    next_page, pulls, query, query_after, refused, unreadable, waiting,
};
use serde_json::{Value, json};

const APP: &str = "acme-industry[bot]";
/// The user agent the reader's client sends, industry's.
const AGENT: &str = "industry";

/// An open pull request from `branch` by `author`, with its own labels and
/// those of the issue it closes.
fn pull(branch: &str, author: &str, own: &[&str], issue: Option<(u64, &[&str])>) -> Value {
    let names =
        |l: &[&str]| json!({"nodes": l.iter().map(|n| json!({"name": n})).collect::<Vec<_>>()});
    let closes: Vec<Value> = issue
        .map(|(n, l)| json!({"number": n, "labels": names(l)}))
        .into_iter()
        .collect();
    // Each its own number, as GitHub's are: a read that holds one twice is
    // no count.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1000);
    json!({
        "number": NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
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
    ];
    assert_eq!(count(&data(pulls), APP), Ok(2));
}

#[test]
fn a_pull_request_not_linked_to_its_issue_counts_as_awaiting_review() {
    // Its issue is halted, but the pull request does not close it, so the
    // issue's marks are not read: it counts, rather than counting nothing.
    let halted = pull("feature/issue-7", "acme-industry", &[], None);
    assert_eq!(count(&data(vec![halted]), APP), Ok(1));
    // Another issue's labels are never taken for its own; it still counts.
    let other = pull(
        "feature/issue-7",
        "acme-industry",
        &[],
        Some((8, &["tehas:running"])),
    );
    assert_eq!(count(&data(vec![other]), APP), Ok(1));
    // Its own labels show a cycle or a refresh on it: in progress, a
    // running cycle and not a review.
    let busy = vec![
        pull("feature/issue-9", "acme-industry", &["tehas:running"], None),
        pull(
            "feature/issue-10",
            "acme-industry",
            &["tehas:refreshing"],
            None,
        ),
    ];
    assert_eq!(count(&data(busy), APP), Ok(0));
}

#[test]
fn an_issue_that_ran_since_the_read_and_runs_no_more_counts_until_the_next() {
    let at = 1_000_000;
    let mut r = Read::new(at, Ok(1));
    r.ran = [4, 5, 6].into();
    let now: BTreeSet<u64> = [5].into();
    assert_eq!(waiting(Some(&r), at + 30, &now), Some(3));
    assert_eq!(waiting(Some(&r), at + 30, &[4, 5, 6].into()), Some(1));
    // A new cycle that has not ended takes its slot as a running one.
    assert_eq!(waiting(Some(&r), at + 30, &[4, 5, 6, 7].into()), Some(1));
    // No fresh count, no count at all.
    assert_eq!(waiting(Some(&r), at + STALE_AFTER + 1, &now), None);
    assert_eq!(waiting(None, at, &now), None);
}

#[test]
fn a_refused_token_or_installation_is_told_from_other_failures() {
    assert!(refused(
        "GitHub answered 401 to the read of pull requests awaiting review"
    ));
    assert!(refused(
        "GitHub did not give the App's installation token (404)"
    ));
    assert!(refused(
        "GitHub did not give the App's installation on acme (404)"
    ));
    assert!(!refused(
        "GitHub answered 502 to the read of pull requests awaiting review"
    ));
    assert!(!refused(
        "120 open pull requests, more than one page of 100"
    ));
}

#[test]
fn more_than_one_read_takes_is_no_count() {
    let mut d = data(Vec::new());
    d["repository"]["pullRequests"]["totalCount"] = json!(PULLS_MAX + 1);
    assert!(count(&d, APP).unwrap_err().contains("more than the 100"));
    assert!(count(&json!({"repository": null}), APP).is_err());
    assert!(count(&json!({"repository": {"pullRequests": {}}}), APP).is_err());
}

#[test]
fn the_query_names_the_repository_in_its_variables() {
    let q = query("acme/web").unwrap();
    assert_eq!(
        q["variables"],
        json!({"owner": "acme", "name": "web", "after": null})
    );
    let next = query_after("acme/web", Some("c1")).unwrap();
    assert_eq!(next["variables"]["after"], "c1");
    assert!(
        next["query"]
            .as_str()
            .unwrap()
            .contains(&format!("first: {PAGE_MAX}, after: $after"))
    );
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
    let ok = Read::new(at, Ok(3));
    assert_eq!(fresh(Some(&ok), at), Some(3));
    assert_eq!(fresh(Some(&ok), at + STALE_AFTER), Some(3));
    assert_eq!(fresh(Some(&ok), at + STALE_AFTER + 1), None);
    assert_eq!(fresh(Some(&ok), at - 1), None, "a read from the future");
    assert_eq!(fresh(Some(&Read::new(at, Err("x".into()))), at), None);
    assert_eq!(fresh(None, at), None);
}

const KEY: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");

fn reader(fake: &testing::fake_github::Fake) -> industry_loop::reviews::Reader {
    let app = github_client::App {
        id: 12345,
        pem: KEY.to_owned(),
    };
    industry_loop::reviews::Reader::new(github_client::Client::new(AGENT, app).with_api(&fake.url))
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
    let mut reads = BTreeMap::new();
    let mut r = reader(&fake);
    let running = BTreeMap::from([("web".to_owned(), BTreeSet::from([7]))]);
    r.read(
        &s,
        &mut reads,
        &running,
        &BTreeSet::new(),
        &BTreeMap::new(),
        1_000,
    )
    .await;
    let mut want = Read::new(1_000, Ok(1));
    want.ran = [7].into();
    want.pulls = reads["web"].pulls.clone();
    assert_eq!(reads["web"], want, "it starts from the issues last running");
    let closes: Vec<u64> = want.pulls.iter().map(|p| p.closes[0].number).collect();
    assert_eq!(closes, [1, 2]);
    let asked = fake.graphql();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0]["variables"],
        json!({"owner": "acme", "name": "acme-web", "after": null})
    );

    // Not due again yet: nothing is asked.
    r.read(
        &s,
        &mut reads,
        &running,
        &BTreeSet::new(),
        &BTreeMap::new(),
        1_030,
    )
    .await;
    assert_eq!(fake.graphql().len(), 1);
}

#[tokio::test]
async fn a_failed_read_keeps_the_client_and_waits_the_same_interval() {
    // No page to answer with: every read fails with a GraphQL error.
    let fake = testing::fake_github::start(testing::fake_github::Script::default());
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    let mut r = reader(&fake);
    let none = BTreeMap::new();
    r.read(
        &s,
        &mut reads,
        &none,
        &BTreeSet::new(),
        &BTreeMap::new(),
        1_000,
    )
    .await;
    assert!(reads["web"].count.is_err(), "{:?}", reads["web"]);
    r.read(
        &s,
        &mut reads,
        &none,
        &BTreeSet::new(),
        &BTreeMap::new(),
        1_030,
    )
    .await;
    assert_eq!(fake.graphql().len(), 1, "not asked again within EVERY");
    r.read(
        &s,
        &mut reads,
        &none,
        &BTreeSet::new(),
        &BTreeMap::new(),
        1_000 + EVERY,
    )
    .await;
    assert_eq!(fake.graphql().len(), 2);
    assert_eq!(fake.mints(), 1, "the token is kept across the failure");
    let asked = |what: &str| {
        fake.requests()
            .iter()
            .filter(|q| q.as_str() == what)
            .count()
    };
    assert_eq!(asked("GET /app"), 1, "and the login");
    assert_eq!(asked("GET /repos/acme/acme-web/installation"), 1);
}

#[tokio::test]
async fn a_github_that_does_not_answer_is_waited_on_only_so_long() {
    // Takes the connection and never answers.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", silent.local_addr().unwrap());
    let app = github_client::App {
        id: 12345,
        pem: KEY.to_owned(),
    };
    let mut r =
        industry_loop::reviews::Reader::new(github_client::Client::new(AGENT, app).with_api(&url))
            .with_within(Duration::from_millis(200));
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    let started = std::time::Instant::now();
    r.read(
        &s,
        &mut reads,
        &BTreeMap::new(),
        &BTreeSet::new(),
        &BTreeMap::new(),
        1_000,
    )
    .await;
    assert!(started.elapsed() < Duration::from_secs(5));
    let e = reads["web"].count.clone().unwrap_err();
    assert!(e.contains("did not answer within"), "{e}");
}

#[test]
fn no_reader_marks_the_wip_unread_and_keeps_the_time_of_the_first_mark() {
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    unreadable(&s, &mut reads, &BTreeSet::new(), 1_000, "no secrets");
    unreadable(&s, &mut reads, &BTreeSet::new(), 1_030, "no secrets");
    assert_eq!(reads["web"].at, 1_000);
    assert!(
        industry_loop::reviews::due(&s, &reads, &BTreeSet::new(), 1_000 + EVERY).contains(&"web")
    );
    unreadable(&s, &mut reads, &BTreeSet::new(), 1_060, "another reason");
    assert_eq!(reads["web"].at, 1_060);
}

#[tokio::test]
async fn a_factory_without_a_wip_is_never_asked_about() {
    let fake = testing::fake_github::start(testing::fake_github::Script::default());
    let s = settings_with(None);
    let mut reads = BTreeMap::new();
    reader(&fake)
        .read(
            &s,
            &mut reads,
            &BTreeMap::new(),
            &BTreeSet::new(),
            &BTreeMap::new(),
            1_000,
        )
        .await;
    assert!(reads.is_empty());
    assert!(fake.requests().is_empty(), "{:?}", fake.requests());
}

/// The same read gives the refresh scheduler each open pull request.
#[test]
fn the_read_names_each_pull_request_for_the_refresh_scheduler() {
    let mut p = pull(
        "feature/issue-4-x",
        "acme-industry[bot]",
        &["tehas:awaiting-merge"],
        Some((4, &["tehas:running"])),
    );
    p["number"] = json!(9);
    p["headRefOid"] = json!("abc1234");
    p["mergeable"] = json!("CONFLICTING");
    p["isCrossRepository"] = json!(false);
    p["isDraft"] = json!(false);
    p["files"] = json!({"totalCount": 1, "nodes": [{"path": "src/a.rs"}]});
    p["closingIssuesReferences"]["nodes"][0]["body"] = json!("Change `lib/b.sh`.");
    let mut theirs = pull("fix/x", "someone", &[], None);
    theirs["number"] = json!(10);
    let got = pulls(&data(vec![p, theirs]), APP);
    assert_eq!(
        got[0],
        Pull {
            number: 9,
            head_sha: "abc1234".to_owned(),
            by_bot: true,
            cross_repo: false,
            draft: false,
            mergeable: Mergeable::Conflicting,
            labels: ["tehas:awaiting-merge".to_owned()].into(),
            closes: vec![Closing {
                number: 4,
                labels: ["tehas:running".to_owned()].into(),
                paths: vec!["lib/b.sh".to_owned()],
            }],
            files: vec!["src/a.rs".to_owned()],
            all_files: true,
        }
    );
    // What GitHub leaves out is read the safe way: not ours to ask for.
    assert!(!got[1].by_bot);
    assert!(got[1].cross_repo);
    assert!(!got[1].draft);
    assert_eq!(got[1].mergeable, Mergeable::Unknown);
    // Files GitHub did not count may be more than were read.
    assert!(!got[1].all_files);
    let q = query("acme/web").unwrap();
    let text = q["query"].as_str().unwrap();
    for field in [
        "headRefOid",
        "mergeable",
        "isCrossRepository",
        "isDraft",
        "files(first: 100)",
        "number body",
    ] {
        assert!(text.contains(field), "{field}");
    }
}

/// A cycle's pull request from any branch is asked for, as the factory's own
/// scan refreshed it: a `finish/issue-<n>` draft after a stop, a
/// `lean/issue-<n>`, a `feature/issue-<n>`. The factory checks it again.
#[test]
fn a_bot_pull_request_from_any_branch_is_asked_for() {
    let cases = [
        ("finish/issue-5", true, "needs-human-attention"),
        ("lean/issue-6", false, "tehas:awaiting-merge"),
        ("feature/issue-7-x", false, "tehas:awaiting-merge"),
    ];
    let mut nodes = Vec::new();
    for (i, (branch, draft, label)) in cases.iter().enumerate() {
        let n = 5 + i as u64;
        let mut p = pull(branch, APP, &[], Some((n, &[label])));
        p["number"] = json!(n + 10);
        p["headRefOid"] = json!("abc1234");
        p["mergeable"] = json!("CONFLICTING");
        p["isCrossRepository"] = json!(false);
        p["isDraft"] = json!(draft);
        p["files"] = json!({"totalCount": 0, "nodes": []});
        nodes.push(p);
    }
    let read = pulls(&data(nodes), APP);
    let d = industry_loop::control::refresh::decide(
        &read,
        &BTreeMap::new(),
        &industry_loop::control::refresh::Line::default(),
        1_000,
    );
    let asked: Vec<u64> = d.asks.iter().map(|a| a.pr).collect();
    assert_eq!(asked, [15, 16, 17]);
}

/// A factory whose refreshes industry schedules is read with no `wip`.
#[test]
fn a_factory_industry_refreshes_is_due_without_a_wip() {
    let s = settings_with(None);
    let reads = BTreeMap::new();
    assert!(industry_loop::reviews::due(&s, &reads, &BTreeSet::new(), 1_000).is_empty());
    let refresh = BTreeSet::from(["web".to_owned()]);
    assert_eq!(
        industry_loop::reviews::due(&s, &reads, &refresh, 1_000),
        ["web"]
    );
}

/// #824: the bodies of the issues that run or may start are read in a query
/// of their own, and each gives the paths it names.
#[test]
fn the_bodies_of_busy_issues_are_read_for_their_paths() {
    assert_eq!(bodies_query("acme/web", &BTreeSet::new()).unwrap(), None);
    let q = bodies_query("acme/web", &BTreeSet::from([4, 9]))
        .unwrap()
        .unwrap();
    assert_eq!(q["variables"], json!({"owner": "acme", "name": "web"}));
    let text = q["query"].as_str().unwrap();
    assert!(
        text.contains("i4: issue(number: 4) { number body }"),
        "{text}"
    );
    assert!(
        text.contains("i9: issue(number: 9) { number body }"),
        "{text}"
    );
    let got = bodies(&json!({"repository": {
        "i4": {"number": 4, "body": "Edit `src/q.rs`."},
        "i9": {"number": 9, "body": "Nothing named."},
        "i10": null,
    }}));
    assert_eq!(
        got,
        BTreeMap::from([(4, vec!["src/q.rs".to_owned()]), (9, Vec::new())])
    );
}

fn numbered(n: u64) -> Value {
    let mut p = pull("feature/issue-1", "someone", &[], None);
    p["number"] = json!(n);
    p
}

fn page(total: u64, numbers: std::ops::Range<u64>, more: bool, cursor: &str) -> Value {
    json!({"repository": {"pullRequests": {
        "totalCount": total,
        "pageInfo": {"hasNextPage": more, "endCursor": cursor},
        "nodes": numbers.map(numbered).collect::<Vec<_>>()}}})
}

#[test]
fn the_pages_are_read_up_to_github_s_count() {
    let first = page(30, 1..26, true, "c1");
    assert_eq!(next_page(&first, 25), Some("c1".to_owned()));
    let last = page(30, 26..31, false, "c2");
    assert_eq!(next_page(&last, 30), None);
    // GitHub says there is more, but the count is read: no page more.
    assert_eq!(next_page(&page(30, 26..31, true, "c2"), 30), None);
    // Past what one read takes, no page more: the count says why.
    assert_eq!(next_page(&page(PULLS_MAX + 1, 1..26, true, "c1"), 25), None);
    let d = joined(vec![first, last]);
    assert_eq!(nodes_of(&d), 30);
    assert_eq!(count(&d, APP), Ok(0));
    assert_eq!(pulls(&d, APP).len(), 30);
}

#[test]
fn pages_that_do_not_add_up_are_no_count() {
    // A pull request opened between the pages.
    let d = joined(vec![
        page(30, 1..26, true, "c1"),
        page(31, 26..32, false, "c2"),
    ]);
    assert!(
        count(&d, APP)
            .unwrap_err()
            .contains("changed while they were read")
    );
    // One closed between them, so a page started one later and one is missing.
    let d = joined(vec![
        page(30, 1..26, true, "c1"),
        page(30, 27..31, false, "c2"),
    ]);
    assert!(
        count(&d, APP)
            .unwrap_err()
            .contains("changed while they were read")
    );
    // The same pull request twice.
    let d = joined(vec![
        page(26, 1..26, true, "c1"),
        page(26, 25..26, false, "c2"),
    ]);
    assert!(count(&d, APP).is_err());
    assert!(count(&joined(Vec::new()), APP).is_err());
}

fn nodes_of(d: &Value) -> usize {
    d["repository"]["pullRequests"]["nodes"]
        .as_array()
        .unwrap()
        .len()
}
