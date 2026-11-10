//! The JSON Web Token an app's key signs, and where industry's secrets keep
//! the app it acts as itself.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use github_app::{
    App, Credentials, Scope, credentials, installation_answer, installation_path, jwt, key_pair,
    login_answer, pem_of_base64, token_answer, token_request,
};
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};

/// A key made for these tests alone, as GitHub hands one out and as PKCS#8.
const KEY: &str = include_str!("fixtures/test-app-key.pem");
const KEY_PKCS8: &str = include_str!("fixtures/test-app-key-pkcs8.pem");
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

fn secrets(text: &str) -> impl Fn(&str) -> Option<String> + '_ {
    move |name| {
        text.lines()
            .filter_map(|l| l.split_once('='))
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.to_owned())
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
fn industrys_own_app_is_both_ids_and_the_key() {
    let key = STANDARD.encode(KEY);
    let text = format!(
        "INDUSTRY_GITHUB_APP_ID=5452597\nINDUSTRY_GITHUB_APP_INSTALLATION=174742089\nINDUSTRY_GITHUB_APP_KEY={key}\n"
    );
    assert_eq!(
        credentials(secrets(&text)).unwrap(),
        Some(Credentials {
            id: 5452597,
            installation: 174742089,
            pem: KEY.to_owned(),
        })
    );
    let shown = format!("{:?}", credentials(secrets(&text)).unwrap().unwrap());
    assert!(
        !shown.contains("PRIVATE"),
        "the key is never shown: {shown}"
    );
    assert_eq!(
        credentials(secrets(&format!("INDUSTRY_GITHUB_APP_KEY={key}\n"))).unwrap(),
        None,
        "a key alone is the factories'"
    );
    for (text, says) in [
        ("INDUSTRY_GITHUB_APP_ID=1\n", "both or neither"),
        (
            "INDUSTRY_GITHUB_APP_ID=1\nINDUSTRY_GITHUB_APP_INSTALLATION=2\n",
            "INDUSTRY_GITHUB_APP_KEY is not",
        ),
        (
            "INDUSTRY_GITHUB_APP_ID=x\nINDUSTRY_GITHUB_APP_INSTALLATION=2\n",
            "not an ID",
        ),
    ] {
        let e = credentials(secrets(text)).unwrap_err();
        assert!(e.contains(says), "{text:?}: {e}");
    }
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
fn token_request_with_and_without_scope() {
    let (path, body) = token_request(7, None);
    assert_eq!(path, "/app/installations/7/access_tokens");
    assert_eq!(body, None);
    let scope = Scope::settings_writer("settings");
    let (path, body) = token_request(7, Some(&scope));
    assert_eq!(path, "/app/installations/7/access_tokens");
    assert_eq!(body, Some(scope.json()));
}

#[test]
fn token_answer_needs_token_and_expiry() {
    assert_eq!(
        token_answer(br#"{"token":"ghs_x","expires_at":"1970-01-01T01:00:00Z"}"#).unwrap(),
        ("ghs_x".to_owned(), 3600)
    );
    for bad in [
        r#"{"expires_at":"1970-01-01T01:00:00Z"}"#,
        r#"{"token":"","expires_at":"1970-01-01T01:00:00Z"}"#,
        r#"{"token":"ghs_x"}"#,
        r#"{"token":"ghs_x","expires_at":"soon"}"#,
        "not json",
    ] {
        assert!(token_answer(bad.as_bytes()).is_err(), "{bad}");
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
    assert_eq!(
        Scope::settings_writer("settings").json(),
        serde_json::json!({
            "repositories": ["settings"],
            "permissions": {"contents": "write", "pull_requests": "write"}
        })
    );
}
