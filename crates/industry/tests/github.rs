//! What industry asks GitHub from the host, through `github-client`, against
//! a fake GitHub: the installation token and an anonymous read.

use std::io;

use industry::backend::Output;
use industry::create::Runner;
use industry::github::{get_anonymous, mint};
use serde_json::json;
use testing::fake_http::{self, Fake};

/// A key made for these tests alone.
const KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const MINT: &str = "/app/installations/174742089/access_tokens";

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
    Host(fake_http::start())
}

#[test]
fn the_token_is_minted_with_the_jwt_as_a_bearer() {
    let h = host();
    h.0.set(
        MINT,
        201,
        &json!({"token": "ghs_installation_token", "expires_at": "2099-01-01T00:00:00Z"}),
    );
    assert_eq!(
        mint(&h, 5452597, 174742089, KEY).unwrap(),
        "ghs_installation_token"
    );
    let seen = h.0.seen();
    let [ask] = seen.as_slice() else {
        panic!("one request: {}", h.0.lines())
    };
    assert_eq!(ask.line(), format!("POST {MINT}"));
    // GitHub decodes an app's JSON Web Token only under `Bearer`.
    let jwt = ask
        .header("authorization")
        .and_then(|a| a.strip_prefix("Bearer "))
        .expect("a bearer");
    assert_eq!(jwt.split('.').count(), 3, "{jwt}");
}

#[test]
fn a_mint_github_refuses_says_why() {
    let h = host();
    h.0.set(MINT, 401, &json!({"message": "Bad credentials"}));
    let e = mint(&h, 5452597, 174742089, KEY).unwrap_err();
    assert!(e.contains("174742089") && e.contains("401"), "{e}");
    h.0.set(MINT, 201, &json!({}));
    let e = mint(&h, 5452597, 174742089, KEY).unwrap_err();
    assert!(e.contains("no token"), "{e}");
    h.0.set_raw(MINT, 201, "not json", &[]);
    let e = mint(&h, 5452597, 174742089, KEY).unwrap_err();
    assert!(e.contains("could not be read"), "{e}");
}

#[test]
fn an_unreachable_github_is_a_reason() {
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", gone.local_addr().unwrap());
    drop(gone);
    let mut h = host();
    h.0.url = url;
    let e = mint(&h, 5452597, 174742089, KEY).unwrap_err();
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
