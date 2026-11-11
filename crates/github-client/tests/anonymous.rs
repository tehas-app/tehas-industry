//! `Anonymous`, GitHub read as a stranger reads it, against a fake GitHub.

use github_client::anonymous::{Anonymous, Seen, clean_words, gate_reserve, last_page};
use serde_json::json;
use testing::fake_http as fake;

const REPO_PATH: &str = "/repos/acme/web";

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
