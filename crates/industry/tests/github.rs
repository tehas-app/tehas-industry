//! What industry asks GitHub from the host, through `github-client`, against
//! a fake GitHub: the app's installation looked up, its token (narrowed or
//! not), its login, and an anonymous read.

use std::io;

use industry::backend::Output;
use industry::create::Runner;
use industry::github::{App, Scope, get_anonymous, login, mint};
use serde_json::json;
use testing::fake_http::{self, Fake};

/// A key made for these tests alone.
const KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const MINT: &str = "/app/installations/174742089/access_tokens";
const LOOKUP: &str = "/repos/acme/w/installation";

fn app() -> App {
    App {
        id: 5452597,
        pem: KEY.to_owned(),
    }
}

/// Runs nothing, and points GitHub's API at the fake.
struct Host(Fake);

impl Runner for Host {
    fn ask(&self, _program: &str, _args: &[String]) -> io::Result<Output> {
        Err(io::Error::other("nothing runs here"))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    fn github_api(&self) -> String {
        self.0.url.clone()
    }
}

fn host() -> Host {
    let h = Host(fake_http::start());
    h.0.set(LOOKUP, 200, &json!({"id": 174742089}));
    h
}

#[test]
fn the_installation_is_looked_up_then_the_token_minted_with_the_jwt_as_a_bearer() {
    let h = host();
    h.0.set(
        MINT,
        201,
        &json!({"token": "ghs_installation_token", "expires_at": "2099-01-01T00:00:00Z"}),
    );
    assert_eq!(
        mint(&h, &app(), "acme/w", None).unwrap(),
        "ghs_installation_token"
    );
    let seen = h.0.seen();
    let [lookup, ask] = seen.as_slice() else {
        panic!("two requests: {}", h.0.lines())
    };
    assert_eq!(lookup.line(), format!("GET {LOOKUP}"));
    assert_eq!(ask.line(), format!("POST {MINT}"));
    for s in [lookup, ask] {
        // GitHub decodes an app's JSON Web Token only under `Bearer`.
        let jwt = s
            .header("authorization")
            .and_then(|a| a.strip_prefix("Bearer "))
            .expect("a bearer");
        assert_eq!(jwt.split('.').count(), 3, "{jwt}");
    }
    // Unscoped: no body. A host command keeps nothing: the next mint looks
    // the installation up again.
    assert!(ask.body.is_empty(), "{:?}", ask.body);
    mint(&h, &app(), "acme/w", None).unwrap();
    assert_eq!(h.0.asked(LOOKUP), 2);
}

#[test]
fn a_scoped_token_names_its_repositories_and_permissions() {
    let h = host();
    h.0.set(
        MINT,
        201,
        &json!({"token": "ghs_scoped", "expires_at": "2099-01-01T00:00:00Z"}),
    );
    let scope = Scope::agents(&["w".to_owned()]);
    assert_eq!(
        mint(&h, &app(), "acme/w", Some(&scope)).unwrap(),
        "ghs_scoped"
    );
    let seen = h.0.seen();
    let sent: serde_json::Value = serde_json::from_str(&seen[1].body).unwrap();
    assert_eq!(sent, scope.json());
}

#[test]
fn a_refused_scope_names_the_repositories() {
    let h = host();
    h.0.set(
        MINT,
        422,
        &json!({"message": "repositories not accessible"}),
    );
    let scope = Scope::agents(&["w".to_owned(), "w-backlog".to_owned()]);
    let e = mint(&h, &app(), "acme/w", Some(&scope)).unwrap_err();
    assert!(
        e.contains("w, w-backlog") && e.contains("not installed"),
        "{e}"
    );
    // Unscoped, a 422 is only a status.
    let e = mint(&h, &app(), "acme/w", None).unwrap_err();
    assert!(e.contains("422") && !e.contains("not installed"), "{e}");
}

#[test]
fn a_missing_installation_says_which_owner() {
    let h = host();
    let e = mint(&h, &app(), "nobody-acme/w", None).unwrap_err();
    assert!(e.contains("nobody-acme") && e.contains("404"), "{e}");
}

#[test]
fn login_is_the_slug_and_bot() {
    let h = host();
    h.0.set("/app", 200, &json!({"slug": "acme-industry"}));
    assert_eq!(login(&h, &app()).unwrap(), "acme-industry[bot]");
    let seen = h.0.seen();
    assert_eq!(seen[0].line(), "GET /app");
    assert!(
        seen[0]
            .header("authorization")
            .unwrap()
            .starts_with("Bearer ey")
    );
    h.0.set("/app", 200, &json!({}));
    assert!(login(&h, &app()).is_err());
}

#[test]
fn a_mint_github_refuses_says_why() {
    let h = host();
    h.0.set(MINT, 401, &json!({"message": "Bad credentials"}));
    let e = mint(&h, &app(), "acme/w", None).unwrap_err();
    assert!(e.contains("acme/w") && e.contains("401"), "{e}");
    h.0.set(MINT, 201, &json!({}));
    let e = mint(&h, &app(), "acme/w", None).unwrap_err();
    assert!(e.contains("no token"), "{e}");
    h.0.set_raw(MINT, 201, "not json", &[]);
    let e = mint(&h, &app(), "acme/w", None).unwrap_err();
    assert!(e.contains("could not be read"), "{e}");
}

#[test]
fn an_unreachable_github_is_a_reason() {
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", gone.local_addr().unwrap());
    drop(gone);
    let mut h = host();
    h.0.url = url;
    let e = mint(&h, &app(), "acme/w", None).unwrap_err();
    assert!(e.contains("could not be reached"), "{e}");
}

#[test]
fn an_anonymous_read_carries_no_credential() {
    let h = host();
    h.0.set("/repos/example-org/tehas", 200, &json!({"private": false}));
    let (status, body) = get_anonymous(&h, "/repos/example-org/tehas").unwrap();
    assert_eq!(status, 200);
    assert_eq!(&body[..], br#"{"private":false}"#);
    let seen = h.0.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].header("authorization"), None);
    assert!(seen[0].header("user-agent").is_some());
}
