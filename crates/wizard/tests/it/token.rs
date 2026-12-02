//! The wizard's read token: the workshop mints it, for one factory's repository,
//! and the wizard keeps it in memory until shortly before it expires. The
//! wizard holds no App key, and asks with the last session that called on
//! the factory: the workshop mints none on the key alone.

use testing::fake_http as fake;

use std::sync::Arc;

use serde_json::json;
use wizard::Workshop;
use wizard::{RENEW_BEFORE, Secret, Token};

const NOW: u64 = 1_800_000_000;
const KEY: &str = "wizard-key-for-the-test";
const SESSION: &str = "a-frame-session";

/// The token of factory `acme`, a session offered.
fn token(f: &fake::Fake) -> Token {
    let t = unoffered(f);
    assert!(t.offer(SESSION), "the first session");
    t
}

fn unoffered(f: &fake::Fake) -> Token {
    let workshop = Workshop::new(&f.url, "http://industry.example.org", Secret::new(KEY)).unwrap();
    Token::from_workshop(Arc::new(workshop), "acme")
}

fn lasting(f: &fake::Fake, value: &str, until: u64) {
    f.set(
        "/wizard/token",
        200,
        &json!({"token": value, "expires_at": "2027-01-15T08:00:00Z", "expires": until}),
    );
}

#[tokio::test]
async fn a_token_is_reused_before_it_expires_and_asked_again_after() {
    let f = fake::start();
    lasting(&f, "ghs_first", NOW + 3600);
    let t = token(&f);
    let got = t.get_at(NOW).await.unwrap();
    assert_eq!(got.expose(), "ghs_first");
    assert_eq!(f.asked("/wizard/token"), 1);
    // Reused while more than RENEW_BEFORE is left.
    let later = NOW + 3600 - RENEW_BEFORE - 1;
    assert_eq!(t.get_at(later).await.unwrap().expose(), "ghs_first");
    assert_eq!(f.asked("/wizard/token"), 1);
    // Then asked again.
    lasting(&f, "ghs_second", NOW + 7200);
    let again = NOW + 3600 - RENEW_BEFORE;
    assert_eq!(t.get_at(again).await.unwrap().expose(), "ghs_second");
    assert_eq!(f.asked("/wizard/token"), 2);
    assert_eq!(RENEW_BEFORE, 300, "five minutes before");
}

#[tokio::test]
async fn the_token_is_asked_with_the_key_for_the_factory_only() {
    let f = fake::start();
    lasting(&f, "ghs_first", NOW + 3600);
    token(&f).get_at(NOW).await.unwrap();
    let seen = f.seen();
    let ask = seen.iter().find(|s| s.path == "/wizard/token").unwrap();
    assert_eq!(ask.method, "POST");
    assert_eq!(ask.headers["x-industry-wizard"], KEY);
    assert_eq!(ask.headers["x-industry-session"], SESSION);
    let body: serde_json::Value = serde_json::from_str(&ask.body).unwrap();
    assert_eq!(body, json!({"factory": "acme"}));
    assert!(ask.query.is_empty() && !ask.path.contains("ghs_"));
}

#[tokio::test]
async fn with_no_session_nothing_is_asked() {
    let f = fake::start();
    lasting(&f, "ghs_first", NOW + 3600);
    let t = unoffered(&f);
    assert!(t.get_at(NOW).await.is_none());
    assert_eq!(f.asked("/wizard/token"), 0);
    // A later session is used, and is not the first.
    assert!(t.offer(SESSION));
    assert!(!t.offer("another-session"));
    assert_eq!(t.get_at(NOW).await.unwrap().expose(), "ghs_first");
    let seen = f.seen();
    let ask = seen.iter().find(|s| s.path == "/wizard/token").unwrap();
    assert_eq!(ask.headers["x-industry-session"], "another-session");
}

#[tokio::test]
async fn a_session_the_workshop_refuses_is_not_asked_with_again() {
    let f = fake::start();
    f.set("/wizard/token", 401, &json!({"error": "sign in first"}));
    let t = token(&f);
    assert!(t.get_at(NOW).await.is_none());
    assert!(t.get_at(NOW).await.is_none());
    assert_eq!(f.asked("/wizard/token"), 1);
    // A new session is the first again.
    lasting(&f, "ghs_first", NOW + 3600);
    assert!(t.offer("new-session"));
    assert_eq!(t.get_at(NOW).await.unwrap().expose(), "ghs_first");
}

#[tokio::test]
async fn a_refused_or_unreachable_workshop_gives_no_token() {
    let f = fake::start();
    f.set(
        "/wizard/token",
        404,
        &json!({"error": "the wizard is not on for that factory"}),
    );
    assert!(token(&f).get_at(NOW).await.is_none());

    // A token already expired is not used, whatever the workshop says next.
    let f = fake::start();
    lasting(&f, "ghs_old", NOW - 1);
    let t = token(&f);
    assert!(t.get_at(NOW).await.is_none());

    // Nowhere to ask.
    let gone = Workshop::new(
        "http://127.0.0.1:9",
        "http://industry.example.org",
        Secret::new(KEY),
    )
    .unwrap();
    let t = Token::from_workshop(Arc::new(gone), "acme");
    t.offer(SESSION);
    assert!(t.get_at(NOW).await.is_none());

    // No the workshop at all: every read is a stranger's.
    assert!(Token::default().get_at(NOW).await.is_none());
}

#[tokio::test]
async fn a_bad_answer_is_no_token() {
    for body in [
        json!({"expires": NOW + 3600}),
        json!({"token": "", "expires": NOW + 3600}),
        json!({"token": "ghs a", "expires": NOW + 3600}),
        json!({"token": "ghs_a"}),
    ] {
        let f = fake::start();
        f.set("/wizard/token", 200, &body);
        assert!(token(&f).get_at(NOW).await.is_none(), "{body}");
    }
}

/// A token ask that fails says why with neither the key, the session nor
/// any token the answer held (rule 5).
#[tokio::test]
async fn a_failed_token_ask_names_no_key_session_or_token() {
    for (status, body) in [
        (401, json!({"error": "sign in first", "token": "ghs_leak"})),
        (500, json!({"error": "ghs_leak"})),
        (200, json!({"token": "ghs_leak two", "expires": NOW + 3600})),
        (200, json!({"token": "ghs_leak"})),
    ] {
        let f = fake::start();
        f.set("/wizard/token", status, &body);
        let w = Workshop::new(&f.url, "http://industry.example.org", Secret::new(KEY)).unwrap();
        let Err(e) = w.token("acme", SESSION).await else {
            panic!("{status} {body}: a token");
        };
        for secret in [KEY, SESSION, "ghs_leak"] {
            assert!(!e.contains(secret), "{status} {body}: {secret} in {e}");
        }
    }
    let gone = Workshop::new(
        "http://127.0.0.1:9",
        "http://industry.example.org",
        Secret::new(KEY),
    )
    .unwrap();
    let Err(e) = gone.token("acme", SESSION).await else {
        panic!("a token from nowhere");
    };
    assert!(!e.contains(KEY) && !e.contains(SESSION), "{e}");
}
