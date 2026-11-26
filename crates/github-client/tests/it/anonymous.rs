//! `Anonymous`, GitHub read as a stranger reads it, against a fake GitHub.

use github_client::anonymous::{Anonymous, Seen, clean_words, gate_reserve, last_page};
use serde_json::json;
use testing::fake_http as fake;

macro_rules! repo_path {
    () => {
        "/repos/acme/web"
    };
}

const REPO_PATH: &str = repo_path!();

#[test]
fn clean_words_keeps_letters_digits_and_spaces() {
    assert_eq!(
        clean_words("repo:other/private x").as_deref(),
        Some("repoother private x")
    );
    let out = clean_words("a:b/c\"d (e) is:open").unwrap();
    for c in [':', '/', '"', '(', ')'] {
        assert!(!out.contains(c), "{out}");
    }
}

#[test]
fn clean_words_keeps_any_language() {
    assert_eq!(
        clean_words("käyttäjä näkymä").as_deref(),
        Some("käyttäjä näkymä")
    );
}

#[test]
fn clean_words_says_no_to_too_little_and_too_much() {
    assert_eq!(clean_words("a"), None);
    assert_eq!(clean_words(""), None);
    assert_eq!(clean_words(":/\""), None);
    assert_eq!(clean_words(&"a".repeat(81)), None);
    assert_eq!(clean_words("ab").as_deref(), Some("ab"));
    assert_eq!(clean_words(&"a".repeat(80)), Some("a".repeat(80)));
}

#[test]
fn clean_words_leaves_one_space_between_words() {
    assert_eq!(clean_words("  a \n\t b  ").as_deref(), Some("a b"));
}

#[test]
fn the_last_page_holds_the_last_five() {
    for n in 1..2000 {
        let (per, page) = last_page(n);
        assert!((1..=100).contains(&per), "{n}");
        let before = (page - 1) * per;
        let on_page = n - before;
        assert!(on_page <= per, "{n}");
        assert!(on_page >= n.min(5), "{n}");
    }
}

#[tokio::test]
async fn visibility_reads_what_github_says() {
    let github = fake::start();
    let a = Anonymous::new_at(&github.url);
    let answers = [
        (200, json!({"private": false}), Seen::Public),
        (
            200,
            json!({"private": false, "visibility": "public"}),
            Seen::Public,
        ),
        (200, json!({"private": true}), Seen::Private),
        (
            200,
            json!({"private": false, "visibility": "internal"}),
            Seen::Private,
        ),
        (404, json!({"message": "Not Found"}), Seen::Private),
        (200, json!({}), Seen::Unknown),
        (200, json!({"private": "false"}), Seen::Unknown),
        (500, json!({"private": false}), Seen::Unknown),
        (301, json!({"private": false}), Seen::Unknown),
    ];
    for (status, body, want) in answers {
        github.set(REPO_PATH, status, &body);
        assert_eq!(a.visibility("acme/web").await, want, "{status} {body}");
    }
}

#[tokio::test]
async fn an_answer_that_is_not_json_is_unknown() {
    let github = fake::start();
    github.set_raw(REPO_PATH, 200, "<html>", &[]);
    let a = Anonymous::new_at(&github.url);
    assert_eq!(a.visibility("acme/web").await, Seen::Unknown);
}

#[tokio::test]
async fn a_token_goes_to_no_plain_http_base_with_an_at() {
    for base in [
        "http://127.0.0.1@evil.example",
        "http://localhost:80@evil.example",
        "http://evil.example@127.0.0.1",
    ] {
        let a = Anonymous::new_at(base);
        let e = a.issue_as("acme/web", 1, Some("t")).await.unwrap_err();
        assert!(e.contains("not sent over plain http"), "{base}: {e}");
    }
}

#[tokio::test]
async fn nothing_listening_is_unknown() {
    let a = Anonymous::new_at("http://127.0.0.1:9");
    assert_eq!(a.visibility("acme/web").await, Seen::Unknown);
}

#[test]
fn the_reserve_is_six_for_each_factory_and_four() {
    assert_eq!(gate_reserve(1), 10);
    assert_eq!(gate_reserve(3), 22);
}

fn an_issue(n: u64) -> serde_json::Value {
    json!({"number": n, "title": "A title", "state": "open", "labels": [], "body": "the body",
           "comments": 0})
}

/// An issue at `n` whose answer says `left` calls remain, renewing at `reset`.
fn set_low(github: &fake::Fake, n: u64, left: &str, reset: &str) {
    set_low_at(
        github,
        &format!("{REPO_PATH}/issues/{n}"),
        &an_issue(n),
        left,
        reset,
    );
}

/// `body` at `path`, with an answer that says `left` calls remain, renewing
/// at `reset`.
fn set_low_at(github: &fake::Fake, path: &str, body: &serde_json::Value, left: &str, reset: &str) {
    github.set_raw(
        path,
        200,
        &body.to_string(),
        &[
            ("x-ratelimit-remaining", left),
            ("x-ratelimit-reset", reset),
        ],
    );
}

fn reset_in(secs: i64) -> String {
    (net::now() + secs).to_string()
}

#[tokio::test]
async fn a_tokenless_read_stops_at_the_reserve() {
    let github = fake::start();
    let a = Anonymous::new_at(&github.url);
    let reset = reset_in(600);
    set_low(&github, 12, "11", &reset);
    assert!(a.issue_as("acme/web", 12, None).await.is_ok());
    set_low(&github, 13, "10", &reset);
    assert!(
        a.issue_as("acme/web", 13, None).await.is_ok(),
        "11 left is above it"
    );
    let seen = github.seen().len();
    github.set(&format!("{REPO_PATH}/issues/14"), 200, &an_issue(14));
    assert!(a.issue_as("acme/web", 14, None).await.is_err());
    assert!(a.search_as("acme/web", "some words", None).await.is_err());
    assert_eq!(github.seen().len(), seen, "nothing was asked");
}

#[tokio::test]
async fn a_reset_gone_by_lifts_the_reserve() {
    let github = fake::start();
    let a = Anonymous::new_at(&github.url);
    set_low(&github, 12, "0", &reset_in(-10));
    assert!(a.issue_as("acme/web", 12, None).await.is_ok());
    github.set(&format!("{REPO_PATH}/issues/13"), 200, &an_issue(13));
    assert!(a.issue_as("acme/web", 13, None).await.is_ok());
}

#[tokio::test]
async fn a_read_with_a_token_neither_honours_nor_sets_the_reserve() {
    let github = fake::start();
    let a = Anonymous::new_at(&github.url);
    let reset = reset_in(600);
    set_low(&github, 12, "0", &reset);
    assert!(a.issue_as("acme/web", 12, Some("t")).await.is_ok());
    assert!(
        a.issue_as("acme/web", 12, None).await.is_ok(),
        "the token's answer set no reserve"
    );
    assert!(
        a.issue_as("acme/web", 12, None).await.is_err(),
        "the tokenless answer did"
    );
    let seen = github.seen().len();
    assert!(a.issue_as("acme/web", 12, Some("t")).await.is_ok());
    assert_eq!(
        github.seen().len(),
        seen + 1,
        "the token's read still asked"
    );
}

const ISSUE: &str = concat!(repo_path!(), "/issues/12");
const SEARCH: &str = "/search/issues";

#[tokio::test]
async fn a_refusal_waits_for_the_reset() {
    for status in [403, 429] {
        let github = fake::start();
        let a = Anonymous::new_at(&github.url);
        let reset = reset_in(60);
        github.set_raw(
            ISSUE,
            status,
            "{\"message\": \"rate limited\"}",
            &[("x-ratelimit-reset", &reset)],
        );
        assert!(a.issue_as("acme/web", 12, None).await.is_err());
        let seen = github.seen().len();
        github.set(ISSUE, 200, &an_issue(12));
        assert!(a.issue_as("acme/web", 12, None).await.is_err());
        assert!(a.search_as("acme/web", "some words", None).await.is_err());
        assert_eq!(github.seen().len(), seen);
    }
}

#[tokio::test]
async fn searches_have_an_allowance_of_their_own() {
    // GitHub counts 10 searches a minute apart from the 60 calls an hour, so
    // a figure from a search says nothing of what the gate has left.
    let github = fake::start();
    let a = Anonymous::new_at(&github.url);
    let reset = reset_in(60);
    set_low_at(&github, SEARCH, &json!({"items": []}), "3", &reset);
    assert!(a.search_as("acme/web", "some words", None).await.is_ok());
    github.set(ISSUE, 200, &an_issue(12));
    assert!(a.issue_as("acme/web", 12, None).await.is_ok());
}

#[tokio::test]
async fn a_refusal_with_a_reset_gone_by_does_not_wait() {
    let github = fake::start();
    let a = Anonymous::new_at(&github.url);
    let reset = reset_in(-10);
    github.set_raw(ISSUE, 403, "{}", &[("x-ratelimit-reset", &reset)]);
    assert!(a.issue_as("acme/web", 12, None).await.is_err());
    github.set(ISSUE, 200, &an_issue(12));
    assert!(a.issue_as("acme/web", 12, None).await.is_ok());
}

#[tokio::test]
async fn a_403_without_a_reset_still_waits() {
    let github = fake::start();
    let a = Anonymous::new_at(&github.url);
    github.set_raw(ISSUE, 403, "{}", &[]);
    assert!(a.issue_as("acme/web", 12, None).await.is_err());
    let seen = github.seen().len();
    assert!(a.search_as("acme/web", "some words", None).await.is_err());
    assert_eq!(github.seen().len(), seen);
}

#[tokio::test]
async fn the_search_query_names_the_repository_once() {
    let github = fake::start();
    let a = Anonymous::new_at(&github.url);
    github.set(
        SEARCH,
        200,
        &json!({"items": [
            {"number": 3, "title": "Three", "state": "open", "body": "not given"},
            {"number": 4, "title": "Four", "state": "closed"},
        ]}),
    );
    let v = a
        .search_as("acme/web", "repo:other/private x", None)
        .await
        .unwrap();
    assert_eq!(
        v["results"],
        json!([
            {"number": 3, "title": "Three", "state": "open"},
            {"number": 4, "title": "Four", "state": "closed"},
        ])
    );
    let seen = github
        .seen()
        .into_iter()
        .find(|c| c.path == SEARCH)
        .unwrap();
    let q = seen
        .query
        .split('&')
        .find_map(|p| p.strip_prefix("q="))
        .unwrap();
    assert_eq!(decode(q), "repo:acme/web is:issue repoother private x");
}

#[tokio::test]
async fn a_search_gives_at_most_five() {
    let github = fake::start();
    let a = Anonymous::new_at(&github.url);
    let items: Vec<serde_json::Value> = (1..=9)
        .map(|n| json!({"number": n, "title": "t", "state": "open"}))
        .collect();
    github.set(SEARCH, 200, &json!({"items": items}));
    let v = a.search_as("acme/web", "some words", None).await.unwrap();
    assert_eq!(v["results"].as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn a_search_with_nothing_left_of_its_words_asks_nothing() {
    let github = fake::start();
    let a = Anonymous::new_at(&github.url);
    assert!(a.search_as("acme/web", "::", None).await.is_err());
    assert_eq!(github.asked(SEARCH), 0);
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}
