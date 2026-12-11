//! The App's setup (I4 slice 22b), what `industry github setup | check`
//! asks, and a command's site (`ports::command_site` on
//! `ports::on_own_runtime`), against a fake GitHub: the manifest's code
//! traded for the App, the App's installations, its login and its
//! installation on an owner, an owner's kind, and a private release read as
//! the App with a token that reads code over that one repository alone.
//! They were provision's and industry-host's tests of the same requests.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use github_client::App;
use github_client::app::{self, Installation, OwnerKind};
use github_client::ports::{self, Reach};
use serde_json::json;
use tehas_ports::{Actor, FileName, Scope, TagName};
use testing::fake_http::{self, Answer, Seen};

const KEY: &str = include_str!("../fixtures/test-app-key.pem");
const AGENT: &str = "industry-test";

fn the_app() -> App {
    App {
        id: 5452597,
        pem: KEY.to_owned(),
    }
}

/// The App's JSON Web Token as a request carried it.
fn jwt_of(s: &Seen) -> Option<&str> {
    s.header("authorization")?.strip_prefix("Bearer ")
}

#[test]
fn login_is_the_slug_and_bot_asked_as_the_app() {
    let f = fake_http::start();
    f.set("/app", 200, &json!({"slug": "acme-industry"}));
    assert_eq!(
        app::login(&f.url, AGENT, &the_app()).unwrap(),
        "acme-industry[bot]"
    );
    let seen = f.seen();
    assert_eq!(seen[0].line(), "GET /app");
    assert_eq!(jwt_of(&seen[0]).unwrap().split('.').count(), 3);
    f.set("/app", 200, &json!({}));
    assert!(app::login(&f.url, AGENT, &the_app()).is_err());
}

#[test]
fn the_apps_permissions_and_installations_are_read_as_the_app() {
    let f = fake_http::start();
    f.set(
        "/app",
        200,
        &json!({"slug": "acme-industry", "permissions": {"issues": "write"}}),
    );
    f.set(
        "/app/installations",
        200,
        &json!([{"id": 7, "account": {"login": "acme"}}, {"id": 0}]),
    );
    let info = app::app_info(&f.url, AGENT, &the_app()).unwrap();
    assert_eq!(info.slug, "acme-industry");
    assert_eq!(info.permissions["issues"], "write");
    assert_eq!(info.permissions.len(), 1);
    assert_eq!(
        app::installations(&f.url, AGENT, &the_app()).unwrap(),
        [(7, "acme".to_owned())]
    );
    assert!(f.seen().iter().all(|s| jwt_of(s).is_some()));
}

#[test]
fn a_missing_installation_is_a_named_outcome_and_others_name_githubs_status() {
    let f = fake_http::start();
    // GitHub's 404: the App is not installed on the owner.
    assert_eq!(
        app::installation(&f.url, AGENT, &the_app(), "nobody-acme/w"),
        Ok(Installation::Missing)
    );
    f.set("/repos/acme/w/installation", 200, &json!({"id": 174742089}));
    assert_eq!(
        app::installation(&f.url, AGENT, &the_app(), "acme/w"),
        Ok(Installation::On(174742089))
    );
    // Any other status is a failure that names the owner and the status.
    f.set("/repos/gone/w/installation", 403, &json!({}));
    assert_eq!(
        app::installation(&f.url, AGENT, &the_app(), "gone/w"),
        Err(
            "the app's installation on gone: GitHub did not give the App's \
             installation on gone (403)"
                .to_owned()
        )
    );
}

#[test]
fn the_code_is_traded_for_the_app_with_no_credential() {
    let f = fake_http::start();
    f.set(
        "/app-manifests/abc123/conversions",
        201,
        &json!({"id": 9, "slug": "acme-industry", "owner": {"login": "acme"}, "pem": KEY,
                "client_id": "Iv1", "client_secret": "s3cret"}),
    );
    let c = app::convert(&f.url, AGENT, "abc123").unwrap();
    assert_eq!(
        (c.id, c.slug.as_str(), c.owner.as_str()),
        (9, "acme-industry", "acme")
    );
    assert!(!format!("{c:?}").contains("s3cret"), "the secret stays out");
    assert_eq!(f.seen()[0].header("authorization"), None);
    // A code is spent once: GitHub's 404 says so, and nothing of the
    // answer is said.
    let e = app::convert(&f.url, AGENT, "spent").unwrap_err();
    assert!(e.contains("404") && e.contains("works once"), "{e}");
    // Not a code: nothing is asked.
    let asked = f.seen().len();
    assert!(app::convert(&f.url, AGENT, "a/b").is_err());
    assert_eq!(f.seen().len(), asked);
}

#[test]
fn an_owner_is_an_organisation_or_a_person_by_its_public_answer() {
    let f = fake_http::start();
    f.set("/users/acme", 200, &json!({"type": "Organization"}));
    f.set("/users/alice", 200, &json!({"type": "User"}));
    assert_eq!(
        app::owner_kind(&f.url, AGENT, "acme"),
        Some(OwnerKind::Organisation)
    );
    assert_eq!(
        app::owner_kind(&f.url, AGENT, "alice"),
        Some(OwnerKind::Person)
    );
    assert_eq!(app::owner_kind(&f.url, AGENT, "nobody"), None);
    assert!(f.seen().iter().all(|s| s.header("authorization").is_none()));
}

/// The minted token, GitHub's storage and what each request carried.
struct Private {
    api: fake_http::Fake,
    storage: fake_http::Fake,
    mints: Arc<Mutex<Vec<String>>>,
}

/// GitHub with `acme/w` private, its release `v1.0.0` carrying one file,
/// which redirects to a storage of another origin.
fn private_release() -> Private {
    let storage = fake_http::start_with(|_| Answer::new(200, "the file"));
    let to = storage.url.clone();
    let mints: Arc<Mutex<Vec<String>>> = Arc::default();
    let kept = Arc::clone(&mints);
    let api = fake_http::start_with(move |s| match (s.method.as_str(), s.path.as_str()) {
        ("GET", "/repos/acme/w") => Answer::new(404, r#"{"message":"Not Found"}"#),
        ("GET", "/repos/acme/w/installation") => Answer::new(200, r#"{"id":174742089}"#),
        ("POST", "/app/installations/174742089/access_tokens") => {
            kept.lock().unwrap().push(s.body.clone());
            Answer::new(
                201,
                r#"{"token":"ghs_readsw","expires_at":"2099-01-01T00:00:00Z"}"#,
            )
        }
        ("GET", "/repos/acme/w/releases") => Answer::new(
            200,
            json!([{"id": 1, "tag_name": "v1.0.0", "draft": false, "prerelease": false,
                    "published_at": "2026-11-01T00:00:00Z",
                    "html_url": "https://github.com/acme/w/releases/tag/v1.0.0",
                    "assets": [{"id": 11, "name": "w.tar.gz", "size": 8}]}])
            .to_string(),
        ),
        ("GET", "/repos/acme/w/releases/assets/11") => {
            Answer::new(302, "").with_header("location", &format!("{to}/w.tar.gz"))
        }
        _ => Answer::new(404, r#"{"message":"Not Found"}"#),
    });
    Private {
        api,
        storage,
        mints,
    }
}

/// A private release read through a command's site as the App: a stranger
/// is refused, so the App mints a token that reads code over that one
/// repository alone; it goes to GitHub's API, never to the storage.
#[test]
fn a_private_release_is_read_with_a_token_over_that_repository_alone() {
    let g = private_release();
    let api = g.api.url.clone();
    let got = ports::on_own_runtime(
        || {
            ports::command_site(
                AGENT,
                "acme/w",
                Reach::App(the_app()),
                Some(&api),
                Duration::from_secs(30),
            )
        },
        ports::HOST,
        |h| {
            let public = h
                .code_host(&Actor::Anonymous)?
                .facts()
                .is_ok_and(|f| f.public);
            let mut code = h.code_host(&Actor::Ours(Scope::Files))?;
            let tag = TagName::new("v1.0.0").unwrap();
            let mut bytes = Vec::new();
            code.download(
                &tag,
                &FileName::new("w.tar.gz").unwrap(),
                1 << 20,
                &mut bytes,
            )?;
            Ok((public, bytes))
        },
    )
    .expect("a site");
    let (public, bytes) = got.expect("the release");
    assert!(!public);
    assert_eq!(bytes, b"the file");
    let mints = g.mints.lock().unwrap().clone();
    assert_eq!(mints.len(), 1, "one token for the pass");
    let body: serde_json::Value = serde_json::from_str(&mints[0]).unwrap();
    assert_eq!(
        body,
        json!({"repositories": ["w"], "permissions": {"contents": "read"}})
    );
    for s in g.api.seen() {
        let auth = s.header("authorization");
        match s.path.as_str() {
            "/repos/acme/w" => assert_eq!(auth, None, "the stranger's read"),
            "/repos/acme/w/installation" | "/app/installations/174742089/access_tokens" => {
                assert_eq!(jwt_of(&s).unwrap().split('.').count(), 3)
            }
            _ => assert_eq!(auth, Some("Bearer ghs_readsw"), "{}", s.line()),
        }
    }
    let stored = g.storage.seen();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].header("authorization"), None);
}

/// A command's site may be made and asked from inside another runtime: its
/// own runs on a thread of its own.
#[tokio::test]
async fn a_commands_pass_runs_from_inside_a_runtime() {
    let f = fake_http::start();
    f.set(
        "/repos/acme/w",
        200,
        &json!({"full_name": "acme/w", "private": false, "has_issues": true,
                "archived": false, "default_branch": "main"}),
    );
    let api = f.url.clone();
    let got = ports::on_own_runtime(
        || {
            ports::command_site(
                AGENT,
                "acme/w",
                Reach::Anonymous,
                Some(&api),
                Duration::from_secs(30),
            )
        },
        ports::HOST,
        |h| h.code_host(&Actor::Anonymous)?.facts(),
    )
    .expect("a site")
    .expect("the facts");
    assert!(got.public);
    let made = ports::on_own_runtime(
        || {
            ports::command_site(
                AGENT,
                "not-a-repo",
                Reach::Anonymous,
                Some(&api),
                Duration::from_secs(1),
            )
        },
        ports::HOST,
        |_| Ok(()),
    );
    assert!(made.is_err(), "a malformed name makes no site");
}

/// The sign-in's client as the fake knows it.
const CLIENT: (&str, &str) = ("client-id", "client-secret");

/// Seconds since the epoch, now.
fn epoch() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A web root that answers each exchange `status` and `body`, with
/// GitHub's request id `id`.
fn web_root(status: u16, body: &str, id: &str) -> fake_http::Fake {
    let (body, id) = (body.to_owned(), id.to_owned());
    fake_http::start_with(move |_| {
        Answer::new(status, body.as_str())
            .with_header("content-type", "application/json")
            .with_header("x-github-request-id", &id)
    })
}

/// The exchange of the code `c0de` at `web`, as the fake's client.
async fn exchange(web: &str) -> (Result<Option<(String, u64)>, String>, Option<String>) {
    app::sign_in_exchange(web, AGENT, CLIENT, "c0de", "https://a.test/cb").await
}

#[tokio::test]
async fn a_sign_in_code_is_exchanged_with_the_client_and_the_redirect_uri_as_given() {
    let gh = github_client::fake::start(github_client::fake::Script::default());
    let before = epoch();
    let redirect = "https://a.test/cb?x=1";
    let (got, _) = app::sign_in_exchange(&gh.url, AGENT, CLIENT, "c0de", redirect).await;
    let (token, until) = got.unwrap().expect("a token");
    assert_eq!(token, github_client::fake::USER_TOKEN);
    // The fake gives eight hours.
    assert!(
        until >= before + 28_800 && until <= epoch() + 28_800,
        "{until}"
    );
    let calls = gh.calls();
    assert_eq!(calls.len(), 1, "one request, the exchange alone");
    let (method, path, auth, body) = &calls[0];
    assert_eq!(method, "POST");
    assert_eq!(path, "/login/oauth/access_token");
    assert_eq!(auth, "", "no credential in a header");
    assert_eq!(
        body,
        &json!({
            "client_id": CLIENT.0,
            "client_secret": CLIENT.1,
            "code": "c0de",
            "redirect_uri": redirect,
        })
    );
}

#[tokio::test]
async fn a_sign_in_exchange_gives_githubs_request_id_with_each_answer() {
    let good = web_root(
        200,
        r#"{"access_token":"ghu_person","token_type":"bearer","expires_in":28800}"#,
        "WEB:good",
    );
    let (got, id) = exchange(&good.url).await;
    assert_eq!(got.unwrap().unwrap().0, "ghu_person");
    assert_eq!(id.as_deref(), Some("WEB:good"));
    let refused = web_root(200, r#"{"error":"bad_verification_code"}"#, "WEB:refused");
    let (got, id) = exchange(&refused.url).await;
    assert_eq!(got, Ok(None));
    assert_eq!(id.as_deref(), Some("WEB:refused"));
    let failed = web_root(
        200,
        r#"{"error":"incorrect_client_credentials"}"#,
        "WEB:failed",
    );
    let (got, id) = exchange(&failed.url).await;
    assert!(got.is_err(), "{got:?}");
    assert_eq!(id.as_deref(), Some("WEB:failed"));
    let down = web_root(503, "{}", "WEB:down");
    let (got, id) = exchange(&down.url).await;
    assert!(got.is_err(), "{got:?}");
    assert_eq!(id.as_deref(), Some("WEB:down"));
    // An id no header may hold, or none at all, is no id.
    let bare = fake_http::start_with(|_| {
        Answer::new(200, r#"{"error":"bad_verification_code"}"#)
            .with_header("content-type", "application/json")
    });
    assert_eq!(exchange(&bare.url).await, (Ok(None), None));
}

#[tokio::test]
async fn only_githubs_refusal_of_the_code_itself_is_none() {
    // GitHub's word for a code that is wrong, past its time or used:
    // "If the verification code you pass is incorrect, expired, or doesn't
    // match what you received in the first request for authorization you
    // will receive this error", `bad_verification_code`.
    let refused = web_root(200, r#"{"error":"bad_verification_code"}"#, "W");
    assert_eq!(exchange(&refused.url).await.0, Ok(None));
    // The gateway's own client refused, a redirect URI GitHub does not
    // take, the person's unverified email, or any other word: the exchange
    // failed, not the code.
    for word in [
        "incorrect_client_credentials",
        "redirect_uri_mismatch",
        "unverified_user_email",
        "access_denied",
        "something_new",
    ] {
        let web = web_root(200, &json!({ "error": word }).to_string(), "W");
        let (got, _) = exchange(&web.url).await;
        let e = got.unwrap_err();
        for secret in [CLIENT.1, "c0de", "a.test"] {
            assert!(!e.contains(secret), "{e}");
        }
    }
    // The fake's client of another secret is that same failure.
    let gh = github_client::fake::start(github_client::fake::Script::default());
    let (got, _) = app::sign_in_exchange(
        &gh.url,
        AGENT,
        ("client-id", "another-secret"),
        "c0de",
        "https://a.test/cb",
    )
    .await;
    let e = got.unwrap_err();
    assert!(!e.contains("another-secret"), "{e}");
}

#[tokio::test]
async fn a_status_not_of_success_fails_the_exchange_whatever_its_body_says() {
    for (status, body) in [
        (503, r#"{"error":"bad_verification_code"}"#),
        (500, r#"{"error":"service_unavailable"}"#),
        (400, r#"{"error":"bad_verification_code"}"#),
        (401, "{}"),
        (502, "not json"),
        (
            302,
            r#"{"access_token":"ghu_person","token_type":"bearer","expires_in":28800}"#,
        ),
    ] {
        let web = web_root(status, body, "W");
        let (got, id) = exchange(&web.url).await;
        let e = got.expect_err(body);
        assert!(e.contains(&status.to_string()), "{status}: {e}");
        assert_eq!(id.as_deref(), Some("W"));
    }
}

#[tokio::test]
async fn no_sign_in_error_holds_a_secret() {
    let gh = github_client::fake::start(github_client::fake::Script::default());
    // A token that never expires is no short lived token: an error, and
    // neither it nor the code nor the secret is in its text.
    let (got, _) =
        app::sign_in_exchange(&gh.url, AGENT, CLIENT, "forever", "https://a.test/cb").await;
    let e = got.unwrap_err();
    for secret in [CLIENT.1, "forever", github_client::fake::USER_TOKEN] {
        assert!(!e.contains(secret), "{e}");
    }
    // GitHub out of reach: an error that names nothing of the request, and
    // no request id.
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", gone.local_addr().unwrap());
    drop(gone);
    let (got, id) = exchange(&url).await;
    let e = got.unwrap_err();
    for secret in [CLIENT.1, "c0de", "a.test"] {
        assert!(!e.contains(secret), "{e}");
    }
    assert_eq!(id, None);
}
