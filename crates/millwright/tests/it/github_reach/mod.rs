//! A fake GitHub for the tests that run `industry-millwright`: a server the
//! binary reaches through `MW_GITHUB_API`, and a `gh` on its PATH that gives
//! the ambient token and nothing else.

#![allow(dead_code)]

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};
use testing::TestDir;
use testing::fake_http::{Answer, Fake, Seen};

pub const TOKEN: &str = "gho_not_a_real_token_for_tests";

/// A `gh` in `dir` that answers `auth token` with [`TOKEN`] and fails
/// anything else, so a call that still went through `gh` shows.
pub fn gh_on_path(dir: &Path) {
    testing::write_exe(
        &dir.join("gh"),
        &format!(
            "#!/bin/sh\n[ \"$*\" = 'auth token' ] && {{ echo {TOKEN}; exit 0; }}\n\
             echo \"gh $*: not faked\" >&2\nexit 1\n"
        ),
    );
}

/// `cmd` set to reach `fake` as `gh` in `dir` is logged in.
pub fn reach<'a>(cmd: &'a mut Command, dir: &Path, fake: &Fake) -> &'a mut Command {
    cmd.env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .env("MW_GITHUB_API", &fake.url)
}

/// A GraphQL answer, or with `None` the error GitHub gives when it cannot
/// answer.
pub fn graphql(answer: Option<&Value>) -> Answer {
    match answer {
        Some(a) => Answer::new(200, a.to_string()),
        None => Answer::new(200, json!({"errors": [{"message": "no"}]}).to_string()),
    }
}

/// The GraphQL requests, each as its variables and its query.
pub fn queries(fake: &Fake) -> Vec<(Value, String)> {
    fake.seen()
        .iter()
        .filter(|a| a.path == "/graphql")
        .map(|a| {
            let v: Value = serde_json::from_str(&a.body).unwrap_or_default();
            (
                v["variables"].clone(),
                v["query"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// Every write: each request but a read and a GraphQL query, as
/// `METHOD path` and its body, one per line.
pub fn writes(fake: &Fake) -> String {
    fake.seen()
        .iter()
        .filter(|a| a.method != "GET" && a.path != "/graphql")
        .map(|a| format!("{} {}\n", a.line(), a.body))
        .collect()
}

/// A scratch directory with the `gh` in it.
pub fn dir(name: &str) -> TestDir {
    let d = TestDir::new(name);
    gh_on_path(&d);
    d
}

pub fn start(answer: impl Fn(&Seen) -> Answer + Send + Sync + 'static) -> Fake {
    testing::fake_http::start_with(answer)
}
