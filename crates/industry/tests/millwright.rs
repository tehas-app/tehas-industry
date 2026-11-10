//! The batch millwright acts as the industry's app.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;

use industry::backend::Output;
use industry::create::Runner;
use industry::github_app::{App, Scope};
use industry::millwright::{act_as, factories};
use settings::{Decides, Millwright};

const KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const NOW: u64 = 1_793_000_000;

/// Answers each call in turn with the next answer.
struct Fake {
    answers: Vec<&'static str>,
    calls: RefCell<Vec<String>>,
}

impl Runner for Fake {
    fn ask(&self, p: &str, a: &[String]) -> io::Result<Output> {
        self.input(p, a, b"")
    }
    fn run(&self, p: &str, a: &[String]) -> io::Result<Output> {
        self.input(p, a, b"")
    }
    fn ask_env(&self, p: &str, a: &[String], _: &[(String, String)]) -> io::Result<Output> {
        self.input(p, a, b"")
    }
    fn input(&self, program: &str, args: &[String], _: &[u8]) -> io::Result<Output> {
        let mut calls = self.calls.borrow_mut();
        let out = self.answers[calls.len().min(self.answers.len() - 1)];
        calls.push(format!("{program} {}", args.join(" ")));
        Ok(Output {
            status: Some(0),
            stdout: out.as_bytes().to_vec(),
            stderr: String::new(),
        })
    }
}

fn decides(repo: &str) -> Decides {
    Decides {
        repo: repo.to_owned(),
        control: 1,
        allowed: vec!["alice".to_owned()],
        max_starts: 2,
        gives_files: false,
    }
}

fn millwright() -> Millwright {
    Millwright {
        model: "m".to_owned(),
        pool: "main".to_owned(),
        tickets: "t".into(),
        factories: BTreeMap::from([
            ("web".to_owned(), decides("acme/web")),
            ("api".to_owned(), decides("acme/api")),
        ]),
    }
}

fn app() -> App {
    App {
        id: 5452597,
        pem: KEY.to_owned(),
    }
}

fn fake() -> Fake {
    Fake {
        answers: vec![
            r#"{"slug":"acme-industry"}"#,
            r#"{"id":77}"#,
            r#"{"token":"ghs_t","expires_at":"2026-10-24T20:00:00Z"}"#,
        ],
        calls: RefCell::default(),
    }
}

#[test]
fn millwright_runs_when_bot_is_me() {
    let r = fake();
    let a = act_as(&r, &millwright(), &app(), NOW).unwrap();
    assert_eq!(a.me, "acme-industry[bot]");
    let fs = factories(&millwright(), &a.me);
    assert_eq!(fs.len(), 2);
    for f in &fs {
        assert_eq!(f.bot, a.me);
        assert_eq!(f.me, a.me);
    }
}

#[test]
fn millwright_token_is_scoped() {
    let r = fake();
    let a = act_as(&r, &millwright(), &app(), NOW).unwrap();
    assert_eq!(a.token, "ghs_t");
    let calls = r.calls.borrow();
    assert!(calls[0].ends_with("/app"), "{calls:?}");
    let want = Scope::agents(&["api".to_owned(), "web".to_owned()]).json();
    assert!(calls[2].contains(&want.to_string()), "{calls:?}");
    assert!(calls[2].ends_with("/app/installations/77/access_tokens"));
}

/// The example settings with acme-web at `tag`.
fn at_tag(tag: &str) -> settings::Settings {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let mut s = settings::load(&example).unwrap();
    s.factories.get_mut("acme-web").unwrap().tag = tag.to_owned();
    s
}

#[test]
fn a_factory_on_a_tehas_older_than_the_minimum_is_skipped_with_one_line() {
    let line = industry::millwright::skipped(&at_tag("v0.25.7"), "acme-web").unwrap();
    assert_eq!(
        line,
        "acme-web: skipped: tehas v0.25.7 is older than v0.26.0, so the app's comments there \
         are not millwright's to trust; upgrade the factory"
    );
    assert!(industry::millwright::skipped(&at_tag("v0.26.0-rc.1"), "acme-web").is_some());
}

#[test]
fn a_factory_at_the_minimum_or_on_a_branch_is_trusted() {
    for tag in ["v0.26.0", "v0.31.2", "main", "one-github-app"] {
        assert_eq!(
            industry::millwright::skipped(&at_tag(tag), "acme-web"),
            None,
            "{tag}"
        );
    }
}
