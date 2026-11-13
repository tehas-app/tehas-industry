//! The batch millwright acts as the industry's app.

use crate::common;

use std::collections::BTreeMap;
use std::io;

use industry::backend::Output;
use industry::create::Runner;
use industry::github::{App, Scope};
use industry::millwright::{act_as, factories};
use settings::{Decides, Millwright};

const KEY: &str = include_str!("../../../github-app/tests/fixtures/test-app-key.pem");

/// Runs nothing; GitHub is a fake that gives the app's login, its
/// installation and a token.
#[derive(Default)]
struct Fake {
    github: common::GitHub,
}

impl Runner for Fake {
    fn ask(&self, _: &str, _: &[String]) -> io::Result<Output> {
        Err(io::Error::other("nothing runs here"))
    }
    fn run(&self, p: &str, a: &[String]) -> io::Result<Output> {
        self.ask(p, a)
    }
    fn github_api(&self) -> String {
        self.github.url()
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
    Fake::default()
}

#[test]
fn millwright_runs_when_bot_is_me() {
    let r = fake();
    let a = act_as(&r, &millwright(), &app()).unwrap();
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
    let a = act_as(&r, &millwright(), &app()).unwrap();
    assert_eq!(a.token, common::MINTED);
    let seen = r.github.seen();
    let lines: Vec<String> = seen.iter().map(|s| s.line()).collect();
    assert_eq!(
        lines,
        [
            "GET /app",
            "GET /repos/acme/api/installation",
            "POST /app/installations/174742089/access_tokens"
        ]
    );
    let want = Scope::agents(&["api".to_owned(), "web".to_owned()]).json();
    let sent: serde_json::Value = serde_json::from_str(&seen[2].body).unwrap();
    assert_eq!(sent, want);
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
    let line = industry::millwright::skipped(&at_tag("v0.26.3"), "acme-web").unwrap();
    assert_eq!(
        line,
        "acme-web: skipped: tehas v0.26.3 is older than v0.27.0, so the app's comments there \
         are not millwright's to trust; upgrade the factory"
    );
    assert!(industry::millwright::skipped(&at_tag("v0.27.0-rc.1"), "acme-web").is_some());
}

#[test]
fn a_factory_at_the_minimum_or_on_a_branch_is_trusted() {
    for tag in ["v0.27.0", "v0.31.2", "main", "one-github-app"] {
        assert_eq!(
            industry::millwright::skipped(&at_tag(tag), "acme-web"),
            None,
            "{tag}"
        );
    }
}
