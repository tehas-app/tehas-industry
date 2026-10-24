//! A factory's GitHub App: the JSON Web Token industry signs with the app's
//! key, and the installation token `gh` trades it for.

use std::cell::RefCell;
use std::io;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use industry::backend::Output;
use industry::create::Runner;
use industry::github_app::{jwt, key_pair, mint};
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use settings::GithubApp;

/// A key made for these tests alone, as GitHub hands one out and as PKCS#8.
const KEY: &str = include_str!("fixtures/test-app-key.pem");
const KEY_PKCS8: &str = include_str!("fixtures/test-app-key-pkcs8.pem");
const NOW: u64 = 1_793_000_000;

fn app() -> GithubApp {
    GithubApp {
        id: 5452597,
        installation: 174742089,
        login: "tehas-app-bot[bot]".to_owned(),
    }
}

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

/// A command's line and the environment it was given.
type Call = (String, Vec<(String, String)>);

/// Answers every command with `status` and `stdout`, and keeps each one's
/// line and environment.
struct Fake {
    status: i32,
    stdout: &'static str,
    calls: RefCell<Vec<Call>>,
}

impl Fake {
    fn new(status: i32, stdout: &'static str) -> Fake {
        Fake {
            status,
            stdout,
            calls: RefCell::default(),
        }
    }
}

impl Runner for Fake {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask_env(program, args, &[])
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask_env(program, args, &[])
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.calls
            .borrow_mut()
            .push((format!("{program} {}", args.join(" ")), env.to_vec()));
        Ok(Output {
            status: Some(self.status),
            stdout: self.stdout.as_bytes().to_vec(),
            stderr: "HTTP 401: A JSON web token could not be decoded".to_owned(),
        })
    }
}

#[test]
fn the_token_is_minted_with_the_jwt_in_the_environment() {
    let r = Fake::new(0, "ghs_installation_token\n");
    assert_eq!(
        mint(&r, &app(), KEY, NOW).unwrap(),
        "ghs_installation_token"
    );
    let calls = r.calls.borrow();
    let [(line, env)] = calls.as_slice() else {
        panic!("one call: {calls:?}")
    };
    assert_eq!(
        line,
        "gh api -X POST app/installations/174742089/access_tokens --jq .token"
    );
    assert_eq!(env.len(), 1);
    assert_eq!(env[0].0, "GH_TOKEN");
    assert_eq!(env[0].1, jwt(5452597, KEY, NOW).unwrap());
    assert!(!line.contains(&env[0].1), "no token on the command line");
}

#[test]
fn a_mint_github_refuses_says_why() {
    let e = mint(&Fake::new(1, ""), &app(), KEY, NOW).unwrap_err();
    assert!(e.contains("174742089") && e.contains("401"), "{e}");
    let e = mint(&Fake::new(0, "\n"), &app(), KEY, NOW).unwrap_err();
    assert!(e.contains("no token"), "{e}");
}
