//! The batch millwright acts as the industry's app.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex};

use industry::millwright::{act_as, factories};
use provision::backend::Output;
use provision::create::Runner;
use provision::github::{App, Reach};
use settings::{Decides, Millwright};
use tehas_ports::fake::{Asked, FakeSite, MemoryTokens, World};
use tehas_ports::{Actor, Covers, ProjectName, Scope, Site};

const KEY: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");

/// Runs nothing; the App's login is its setup's answer, and its tokens are
/// minted by tehas's fake site over a `World` of `acme/api`, which the App
/// is granted with `acme/web` (I4 slice 22c).
struct Fake {
    world: World,
    tokens: Arc<MemoryTokens>,
    /// The App each login was asked of, by its ID.
    logins: RefCell<Vec<u64>>,
    /// Each site's repository and who it acts as.
    sites: Mutex<Vec<(String, &'static str)>>,
}

impl Runner for Fake {
    fn ask(&self, _: &str, _: &[String]) -> io::Result<Output> {
        Err(io::Error::other("nothing runs here"))
    }
    fn run(&self, p: &str, a: &[String]) -> io::Result<Output> {
        self.ask(p, a)
    }
    fn github_api(&self) -> String {
        // Nothing listens there: no test reaches GitHub.
        "http://127.0.0.1:9".to_owned()
    }
    fn app_login(&self, app: &App) -> Result<String, String> {
        self.logins.borrow_mut().push(app.id);
        Ok("acme-industry[bot]".to_owned())
    }
    fn code_host_site(&self, repo: &str, reach: Reach) -> Result<Arc<dyn Site>, String> {
        let kind = match reach {
            Reach::App(_) => "app",
            Reach::Operator(_) => "operator",
            Reach::Anonymous => "anonymous",
        };
        self.sites.lock().unwrap().push((repo.to_owned(), kind));
        let tokens: Arc<dyn tehas_ports::TokenStore> = self.tokens.clone();
        Ok(Arc::new(FakeSite::new(&self.world).with_tokens(tokens)))
    }
}

fn decides(repo: &str) -> Decides {
    Decides {
        repo: repo.to_owned(),
        control: 1,
        allowed: vec!["alice".to_owned()],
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
    let world = World::new().named("acme/api").grant(&["acme/web"]);
    let tokens = Arc::new(MemoryTokens::new(world.clock()));
    Fake {
        world,
        tokens,
        logins: RefCell::default(),
        sites: Mutex::default(),
    }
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
    assert!(a.token.starts_with("minted-"), "{}", a.token);
    // The login once, then one mint as the App on the first repository's
    // site, an agent's token over the factories' repositories and no more.
    assert_eq!(*r.logins.borrow(), [5452597]);
    assert_eq!(*r.sites.lock().unwrap(), [("acme/api".to_owned(), "app")]);
    assert_eq!(r.world.sent(), 1);
    assert_eq!(r.world.sent_by(&Actor::Ours(Scope::Agent)), 1);
    let kept: Vec<(Covers, Scope)> = r
        .tokens
        .asked()
        .into_iter()
        .filter_map(|a| match a {
            Asked::Keep(covers, scope) => Some((covers, scope)),
            Asked::Forget(..) => None,
        })
        .collect();
    let [(Covers::Projects { projects, .. }, Scope::Agent)] = kept.as_slice() else {
        panic!("{kept:?}")
    };
    assert_eq!(
        projects.as_slice(),
        [ProjectName::new("acme/api"), ProjectName::new("acme/web")]
    );
}

/// The example settings with acme-web at `tag`.
fn at_tag(tag: &str) -> settings::Settings {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let mut s = settings::load(&example).unwrap();
    s.factories.get_mut("acme-web").unwrap().tag = tag.to_owned();
    s
}

/// Millwright does not act on a factory industry does not manage: one on a
/// tehas older than `factory_api::LOWEST`.
#[test]
fn a_factory_on_a_tehas_older_than_lowest_is_skipped_with_one_line() {
    let line = industry::millwright::skipped(&at_tag("v0.37.0"), "acme-web").unwrap();
    assert_eq!(
        line,
        "acme-web: skipped: tehas v0.37.0 is older than v1.0.0, the lowest release industry \
         manages; set the factory's tag to v1.0.0 or later; upgrade the factory"
    );
    assert!(industry::millwright::skipped(&at_tag("v1.0.0-rc.1"), "acme-web").is_some());
}

#[test]
fn a_factory_at_lowest_or_on_a_branch_is_trusted() {
    for tag in ["v1.0.0", "v1.2.0-beta.2", "main", "one-github-app"] {
        assert_eq!(
            industry::millwright::skipped(&at_tag(tag), "acme-web"),
            None,
            "{tag}"
        );
    }
}

fn answered(status: i32, stdout: &str, stderr: &str) -> io::Result<Output> {
    Ok(Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
    })
}

fn api_with(features: &[&str]) -> String {
    serde_json::json!({"api": 1, "tehas": "v0.30.2", "repo": "acme/web", "features": features})
        .to_string()
}

/// Every start is the factory's `tehas start` (#819): millwright starts work
/// only where the factory's api lists `host-start` with the rest of
/// `NEEDED`. A factory without it, or an answer that does not read, starts
/// nothing, and no label stands in.
#[test]
fn a_start_needs_host_start_in_the_factory_s_api() {
    use industry::millwright::can_start;

    assert_eq!(
        can_start(answered(0, &api_with(&factory_api::NEEDED), "")),
        Ok(())
    );
    let without: Vec<&str> = factory_api::NEEDED
        .into_iter()
        .filter(|f| *f != factory_api::HOST_START)
        .collect();
    assert_eq!(
        can_start(answered(0, &api_with(&without), "")),
        Err("tehas api: the factory lacks \"host-start\"".to_owned())
    );
    // A feature of a similar name is not the feature.
    let mut similar = without.clone();
    similar.push("host-start-later");
    assert!(can_start(answered(0, &api_with(&similar), "")).is_err());

    let unread = [
        can_start(Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "no answer in time",
        ))),
        can_start(answered(1, "", "boom")),
        can_start(answered(0, "not json", "")),
        can_start(answered(
            0,
            &api_with(&factory_api::NEEDED).replace(r#""api":1"#, r#""api":2"#),
            "",
        )),
        can_start(Ok(Output {
            status: None,
            stdout: Vec::new(),
            stderr: String::new(),
        })),
    ];
    for e in unread {
        let e = e.unwrap_err();
        assert!(e.starts_with("tehas api: "), "{e}");
    }
}

/// Only an answer that records the host's approval of the issue asked for
/// is a start.
#[test]
fn a_host_start_is_taken_only_from_an_answer_that_records_it() {
    use industry::millwright::started;

    let ok = r#"{"api": 1, "issue": 7, "approval": {"at": "2026-11-14T10:00:00Z", "by": "host", "how": "host", "body_sha256": "a", "title_sha256": "b"}, "cleared": false}"#;
    assert_eq!(started(answered(0, ok, ""), 7), Ok(()));

    let e = started(answered(0, ok, ""), 8).unwrap_err();
    assert!(e.contains("no host approval of #8"), "{e}");
    let e = started(answered(1, "", "#7 is closed"), 7).unwrap_err();
    assert_eq!(e, "tehas start 7: refused: #7 is closed");
    let e = started(answered(78, "", "TEHAS_REPO unset"), 7).unwrap_err();
    assert_eq!(e, "tehas start 7: exit 78: TEHAS_REPO unset");
    let e = started(answered(0, "approved #7", ""), 7).unwrap_err();
    assert!(e.starts_with("tehas start 7: "), "{e}");
    let e = started(Err(io::Error::other("incus: gone")), 7).unwrap_err();
    assert_eq!(e, "tehas start 7: incus: gone");
}

/// `tehas start` reads the issue with `gh`, which in a factory is the shim
/// on the login `PATH`, so the command gets that `PATH` and the user's
/// `HOME`, as the refresh ask does.
#[test]
fn incus_runs_tehas_start_as_the_factory_s_user() {
    let i = provision::backend::Incus {
        user: "tehas".to_owned(),
    };
    assert_eq!(
        i.start_args("acme-web", 7).unwrap(),
        [
            "exec",
            "acme-web",
            "--cwd",
            "/home/tehas",
            "--",
            "runuser",
            "-u",
            "tehas",
            "--",
            "env",
            "HOME=/home/tehas",
            "PATH=/home/tehas/tehas/shim:/home/tehas/tehas/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            "/home/tehas/tehas/bin/tehas",
            "start",
            "7",
            "--json",
        ]
    );
    assert_eq!(i.start_args("acme-web", 0), None);
    assert_eq!(i.start_args("acme-web", factory_api::ISSUE_MAX + 1), None);
}
