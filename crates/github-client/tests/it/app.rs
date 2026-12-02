//! The JSON Web Token an app's key signs, and where industry's secrets keep
//! the app it acts as itself.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use github_client::app::{
    App, Scope, installation_answer, installation_path, installation_token, jwt, key_pair,
    login_answer, pem_of_base64,
};
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};

/// A key made for these tests alone, as GitHub hands one out and as PKCS#8.
const KEY: &str = include_str!("../fixtures/test-app-key.pem");
const KEY_PKCS8: &str = include_str!("../fixtures/test-app-key-pkcs8.pem");
const NOW: u64 = 1_793_000_000;

fn part(jwt: &str, n: usize) -> serde_json::Value {
    let p = jwt.split('.').nth(n).unwrap();
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(p).unwrap()).unwrap()
}

#[test]
fn the_jwt_names_the_app_and_lasts_under_ten_minutes() {
    let t = jwt(5452597, KEY, NOW).unwrap();
    assert_eq!(t.split('.').count(), 3);
    assert_eq!(
        part(&t, 0),
        serde_json::json!({"alg": "RS256", "typ": "JWT"})
    );
    assert_eq!(
        part(&t, 1),
        serde_json::json!({"iat": NOW - 60, "exp": NOW + 540, "iss": "5452597"})
    );
}

#[test]
fn the_jwt_is_signed_with_the_apps_key() {
    for pem in [KEY, KEY_PKCS8] {
        let t = jwt(1, pem, NOW).unwrap();
        let (signed, signature) = t.rsplit_once('.').unwrap();
        let public = key_pair(KEY).unwrap().public().as_ref().to_vec();
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, public)
            .verify(
                signed.as_bytes(),
                &URL_SAFE_NO_PAD.decode(signature).unwrap(),
            )
            .expect("the signature checks with the key's public half");
    }
}

#[test]
fn a_key_that_is_not_an_rsa_key_is_refused() {
    for pem in [
        "",
        "not a key",
        "-----BEGIN RSA PRIVATE KEY-----\nbm90IGEga2V5\n-----END RSA PRIVATE KEY-----\n",
        "-----BEGIN PRIVATE KEY-----\n!!!\n-----END PRIVATE KEY-----\n",
    ] {
        let e = jwt(1, pem, NOW).unwrap_err();
        assert!(e.contains("not an RSA private key"), "{pem:?}: {e}");
        assert!(!e.contains("bm90"), "the key is never printed: {e}");
    }
}

#[test]
fn the_key_is_the_base64_of_its_pem_file() {
    assert_eq!(pem_of_base64(&STANDARD.encode(KEY)).unwrap(), KEY);
    let e = pem_of_base64("not base64!").unwrap_err();
    assert!(e.contains("base64 -w0"), "{e}");
    let e = pem_of_base64(&STANDARD.encode("not a key")).unwrap_err();
    assert!(e.contains("not an RSA private key"), "{e}");
}

#[test]
fn the_app_is_an_id_and_a_key_and_shows_no_key() {
    let app = App::from(5452597, &STANDARD.encode(KEY)).unwrap();
    assert_eq!(app.id, 5452597);
    assert_eq!(app.pem, KEY);
    let shown = format!("{app:?}");
    assert!(
        shown.contains("5452597") && !shown.contains("PRIVATE"),
        "{shown}"
    );
    assert!(App::from(0, &STANDARD.encode(KEY)).is_err());
    assert!(App::from(1, "not a key").is_err());
}

#[test]
fn the_mint_answer_needs_token_and_expiry() {
    let t =
        installation_token(br#"{"token":"ghs_x","expires_at":"1970-01-01T01:00:00Z"}"#).unwrap();
    assert_eq!(
        (t.value.clone(), t.expires().unwrap()),
        ("ghs_x".to_owned(), 3600)
    );
    for bad in [
        r#"{"expires_at":"1970-01-01T01:00:00Z"}"#,
        r#"{"token":"","expires_at":"1970-01-01T01:00:00Z"}"#,
        r#"{"token":"ghs_x"}"#,
        r#"{"token":"ghs_x","expires_at":"soon"}"#,
        "not json",
    ] {
        assert!(
            installation_token(bad.as_bytes())
                .and_then(|t| t.expires())
                .is_err(),
            "{bad}"
        );
    }
}

#[test]
fn installation_answer_reads_id() {
    assert_eq!(installation_answer(br#"{"id":77}"#).unwrap(), 77);
    assert!(installation_answer(b"{}").is_err());
    assert_eq!(
        installation_path("acme/w").unwrap(),
        "/repos/acme/w/installation"
    );
    for bad in ["acme", "acme/", "/w", "a/b/c", "a/..", "a b/c"] {
        assert!(installation_path(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_mint_is_asked_at_the_installation_path() {
    assert_eq!(
        github_client::app::access_tokens_path(174742089),
        "/app/installations/174742089/access_tokens"
    );
}

#[test]
fn the_token_and_its_expiry_are_read_from_the_answer() {
    let t = github_client::app::installation_token(
        br#"{"token":"ghs_one","expires_at":"2026-10-29T12:30:05Z"}"#,
    )
    .unwrap();
    assert_eq!(t.value, "ghs_one");
    assert_eq!(t.expires(), Ok(1_793_277_005));
    assert!(!format!("{t:?}").contains("ghs_one"));

    let bare = github_client::app::installation_token(br#"{"token":"ghs_one"}"#).unwrap();
    assert_eq!(bare.expires_at, None);
    assert!(bare.expires().is_err());
}

#[test]
fn an_answer_without_a_good_token_is_refused() {
    for answer in [
        &b"not json"[..],
        br#"{}"#,
        br#"{"token":""}"#,
        br#"{"token":"two words"}"#,
        br#"{"token":7}"#,
    ] {
        let e = github_client::app::installation_token(answer).unwrap_err();
        assert!(e.starts_with("GitHub's answer"), "{e}");
    }
}

/// An answer that holds a token but is refused, or whose expiry cannot be
/// read, says so without the token (rule 5).
#[test]
fn a_refused_mint_answer_names_no_token() {
    for answer in [
        &br#"{"token":"ghs_secret two"}"#[..],
        br#"{"token":"ghs_secret\n","expires_at":"2099-01-01T00:00:00Z"}"#,
        br#"{"token":"ghs_secret","expires_at":"soon"}"#,
        br#"{"token":"ghs_secret"}"#,
        br#"{"token":"ghs_secret","#,
    ] {
        let e = installation_token(answer)
            .and_then(|t| t.expires())
            .unwrap_err();
        assert!(!e.contains("ghs_secret"), "{e}");
    }
}

#[test]
fn login_answer_adds_bot() {
    assert_eq!(
        login_answer(br#"{"slug":"acme-industry","id":1}"#).unwrap(),
        "acme-industry[bot]"
    );
    assert!(login_answer(b"{}").is_err());
}

#[test]
fn scope_values_are_the_specs() {
    let repos = ["w".to_owned(), "w-backlog".to_owned()];
    assert_eq!(
        Scope::agents(&repos).json(),
        serde_json::json!({
            "repositories": ["w", "w-backlog"],
            "permissions": {
                "issues": "write", "pull_requests": "write",
                "contents": "read", "metadata": "read"
            }
        })
    );
}

#[test]
fn the_settings_pull_scope_only_reads_code() {
    assert_eq!(
        Scope::read(&["industry-settings".to_owned()]).json(),
        serde_json::json!({
            "repositories": ["industry-settings"],
            "permissions": {"contents": "read"}
        })
    );
}

#[test]
fn github_times_are_read() {
    use github_client::app::epoch_of;
    assert_eq!(epoch_of("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(epoch_of("2026-10-29T12:30:05Z"), Some(1_793_277_005));
    assert_eq!(epoch_of("2000-02-29T00:00:00Z"), Some(951_782_400));
    assert_eq!(epoch_of("2026-10-29 12:30:05"), None);
    assert_eq!(epoch_of("2026-13-01T00:00:00Z"), None);
}
