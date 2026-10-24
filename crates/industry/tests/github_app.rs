//! The installation token industry gets for an app through `gh`.

use std::cell::RefCell;
use std::io;

use industry::backend::Output;
use industry::create::Runner;
use industry::github_app::{jwt, mint};

/// A key made for these tests alone.
const KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const NOW: u64 = 1_793_000_000;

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
        mint(&r, 5452597, 174742089, KEY, NOW).unwrap(),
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
    let e = mint(&Fake::new(1, ""), 5452597, 174742089, KEY, NOW).unwrap_err();
    assert!(e.contains("174742089") && e.contains("401"), "{e}");
    let e = mint(&Fake::new(0, "\n"), 5452597, 174742089, KEY, NOW).unwrap_err();
    assert!(e.contains("no token"), "{e}");
}
