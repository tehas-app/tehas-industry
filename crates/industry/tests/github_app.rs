//! The installation token industry gets for an app through `curl`.

use std::cell::RefCell;
use std::io;

use industry::backend::Output;
use industry::create::Runner;
use industry::github_app::{App, Scope, jwt, login, mint, mint_installation};

/// A key made for these tests alone.
const KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const NOW: u64 = 1_793_000_000;

/// A command's line and what it was given on stdin.
type Call = (String, String);

/// Answers every command with `status` and `stdout`, and keeps each one's
/// line and stdin.
struct Fake {
    /// Each call's status, stdout and stderr; the last answers every call
    /// after it.
    answers: Vec<(i32, &'static str, &'static str)>,
    calls: RefCell<Vec<Call>>,
}

const E401: &str = "curl: (22) The requested URL returned error: 401";

impl Fake {
    fn new(status: i32, stdout: &'static str) -> Fake {
        Fake::then(vec![(status, stdout, E401)])
    }

    fn then(answers: Vec<(i32, &'static str, &'static str)>) -> Fake {
        Fake {
            answers,
            calls: RefCell::default(),
        }
    }
}

fn app() -> App {
    App {
        id: 5452597,
        pem: KEY.to_owned(),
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
        let mut calls = self.calls.borrow_mut();
        let (status, stdout, stderr) = self.answers[calls.len().min(self.answers.len() - 1)];
        calls.push((
            format!("{program} {}", args.join(" ")),
            String::from_utf8_lossy(stdin).into_owned(),
        ));
        Ok(Output {
            status: Some(status),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.to_owned(),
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
        mint_installation(&r, 5452597, 174742089, KEY, NOW).unwrap(),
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
    let e = mint_installation(&Fake::new(22, ""), 5452597, 174742089, KEY, NOW).unwrap_err();
    assert!(e.contains("174742089") && e.contains("401"), "{e}");
    let e = mint_installation(&Fake::new(0, "{}"), 5452597, 174742089, KEY, NOW).unwrap_err();
    assert!(e.contains("no token"), "{e}");
    let e = mint_installation(&Fake::new(0, "not json"), 5452597, 174742089, KEY, NOW).unwrap_err();
    assert!(e.contains("no token"), "{e}");
}

const TOKEN: &str = r#"{"token":"ghs_scoped","expires_at":"2026-10-24T20:00:00Z"}"#;

#[test]
fn mint_looks_up_then_mints() {
    let r = Fake::then(vec![(0, r#"{"id":77}"#, ""), (0, TOKEN, "")]);
    let scope = Scope::settings_writer("w");
    assert_eq!(
        mint(&r, &app(), "lookup-acme/w", Some(&scope), NOW).unwrap(),
        "ghs_scoped"
    );
    let jwt = jwt(5452597, KEY, NOW).unwrap();
    let calls = r.calls.borrow();
    let [(first, in1), (second, in2)] = calls.as_slice() else {
        panic!("two calls: {calls:?}")
    };
    assert_eq!(
        first,
        "curl -fsS --max-time 30 -X GET -H @- -H Accept: application/vnd.github+json \
         https://api.github.com/repos/lookup-acme/w/installation"
    );
    assert!(
        second.starts_with("curl -fsS --max-time 30 -X POST -H @- "),
        "{second}"
    );
    assert!(second.ends_with("https://api.github.com/app/installations/77/access_tokens"));
    assert!(second.contains(&scope.json().to_string()), "{second}");
    for (line, stdin) in [(first, in1), (second, in2)] {
        assert_eq!(stdin, &format!("Authorization: Bearer {jwt}\n"));
        assert!(!line.contains(&jwt), "no token on the command line");
    }
    drop(calls);
}

#[test]
fn an_unscoped_mint_sends_no_body_and_looks_up_each_time() {
    for _ in 0..2 {
        let r = Fake::then(vec![(0, r#"{"id":77}"#, ""), (0, TOKEN, "")]);
        mint(&r, &app(), "acme/w", None, NOW).unwrap();
        let calls = r.calls.borrow();
        assert_eq!(calls.len(), 2, "no cache: a lookup then a mint");
        assert!(!calls[1].0.contains(" -d "), "unscoped: no body");
    }
}

#[test]
fn mint_422_names_the_repos_only_on_curls_422() {
    let r = Fake::then(vec![
        (0, r#"{"id":78}"#, ""),
        (22, "", "curl: (22) The requested URL returned error: 4220"),
    ]);
    let scope = Scope::agents(&["w".to_owned()]);
    // "4220" is not a 422 phrase of curl's; the failure is passed on as is.
    let e = mint(&r, &app(), "acme/w", Some(&scope), NOW).unwrap_err();
    assert!(e.contains("4220") && !e.contains("not installed"), "{e}");
}

#[test]
fn mint_422_names_the_repos() {
    let r = Fake::then(vec![
        (0, r#"{"id":78}"#, ""),
        (22, "", "curl: (22) The requested URL returned error: 422"),
    ]);
    let scope = Scope::agents(&["w".to_owned(), "w-backlog".to_owned()]);
    let e = mint(&r, &app(), "acme/w", Some(&scope), NOW).unwrap_err();
    assert!(e.contains("w, w-backlog") && !e.contains("no token"), "{e}");
}

#[test]
fn a_missing_installation_says_which_owner() {
    let r = Fake::then(vec![(
        22,
        "",
        "curl: (22) The requested URL returned error: 404",
    )]);
    let e = mint(&r, &app(), "nobody-acme/w", None, NOW).unwrap_err();
    assert!(e.contains("nobody-acme") && e.contains("404"), "{e}");
}

#[test]
fn login_is_the_slug_and_bot_with_the_jwt_on_stdin() {
    let r = Fake::new(0, r#"{"slug":"acme-industry"}"#);
    assert_eq!(login(&r, &app(), NOW).unwrap(), "acme-industry[bot]");
    let calls = r.calls.borrow();
    let [(line, stdin)] = calls.as_slice() else {
        panic!("one call: {calls:?}")
    };
    assert_eq!(
        line,
        "curl -fsS --max-time 30 -X GET -H @- -H Accept: application/vnd.github+json \
         https://api.github.com/app"
    );
    let jwt = jwt(5452597, KEY, NOW).unwrap();
    assert_eq!(stdin, &format!("Authorization: Bearer {jwt}\n"));
    assert!(!line.contains(&jwt));
    drop(calls);
    assert!(login(&Fake::new(0, "{}"), &app(), NOW).is_err());
}
