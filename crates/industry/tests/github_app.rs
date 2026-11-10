//! The installation token industry gets for an app through `curl`.

use std::cell::RefCell;
use std::io;

use industry::backend::Output;
use industry::create::Runner;
use industry::github_app::{jwt, mint};

/// A key made for these tests alone.
const KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const NOW: u64 = 1_793_000_000;

/// A command's line and what it was given on stdin.
type Call = (String, String);

/// Answers every command with `status` and `stdout`, and keeps each one's
/// line and stdin.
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
        _env: &[(String, String)],
    ) -> io::Result<Output> {
        self.input(program, args, b"")
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        self.calls.borrow_mut().push((
            format!("{program} {}", args.join(" ")),
            String::from_utf8_lossy(stdin).into_owned(),
        ));
        Ok(Output {
            status: Some(self.status),
            stdout: self.stdout.as_bytes().to_vec(),
            stderr: "curl: (22) The requested URL returned error: 401".to_owned(),
        })
    }
}

#[test]
fn the_token_is_minted_with_the_jwt_as_a_bearer_on_stdin() {
    let r = Fake::new(
        0,
        r#"{"token":"ghs_installation_token","expires_at":"2026-10-24T20:00:00Z"}"#,
    );
    assert_eq!(
        mint(&r, 5452597, 174742089, KEY, NOW).unwrap(),
        "ghs_installation_token"
    );
    let calls = r.calls.borrow();
    let [(line, stdin)] = calls.as_slice() else {
        panic!("one call: {calls:?}")
    };
    assert_eq!(
        line,
        "curl -fsS --max-time 30 -X POST -H @- -H Accept: application/vnd.github+json \
         https://api.github.com/app/installations/174742089/access_tokens"
    );
    // GitHub decodes an app's JSON Web Token only under `Bearer`; `gh`
    // sends `token`, which GitHub answers with 401.
    let jwt = jwt(5452597, KEY, NOW).unwrap();
    assert_eq!(stdin, &format!("Authorization: Bearer {jwt}\n"));
    assert!(!line.contains(&jwt), "no token on the command line");
}

#[test]
fn a_mint_github_refuses_says_why() {
    let e = mint(&Fake::new(22, ""), 5452597, 174742089, KEY, NOW).unwrap_err();
    assert!(e.contains("174742089") && e.contains("401"), "{e}");
    let e = mint(&Fake::new(0, "{}"), 5452597, 174742089, KEY, NOW).unwrap_err();
    assert!(e.contains("no token"), "{e}");
    let e = mint(&Fake::new(0, "not json"), 5452597, 174742089, KEY, NOW).unwrap_err();
    assert!(e.contains("could not be read"), "{e}");
}
