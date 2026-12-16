//! The fixtures and stubs the workshop's test files share.

use queue::{Item, State};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use workshop_sessions::{Input, Sink};
use workshop_sync::obeya::{AnnexKeys, Grant, Grants};

/// The factory most tests run.
pub const FACTORY: &str = "acme-web";
pub const REPO: &str = "acme/acme-web";
pub const LANDING: &str = "industry.example.org";
/// A factory the workshop knows, which Obeya is not on for.
pub const OFF: &str = "acme-api";
pub const OBEYA: &str = "http://obeya.tehas";
pub const OBEYA_KEY: &str = "obeya-key-not-real";

/// The grants the rigs give Obeya: every one a person's route asks, so
/// a route's test meets the route and not a grant's refusal (#2271).
/// `factory.read` is left out: an annex reading as itself is its own test.
pub fn person_grants() -> Grants {
    Grants::of(Grant::ALL.into_iter().filter(|g| *g != Grant::FactoryRead))
}

/// The door's table as the rigs serve Obeya: its key and
/// [`person_grants`].
pub fn obeya_keys() -> AnnexKeys {
    AnnexKeys::new()
        .with_key("obeya".into(), OBEYA_KEY.into())
        .with_grants("obeya".into(), person_grants())
}

/// Stands in for the session: keeps what it is handed.
#[derive(Default)]
pub struct Double(pub Mutex<Vec<Input>>);

impl Sink for Double {
    fn input(&self, i: Input) {
        self.0.lock().unwrap().push(i);
    }
}

impl Double {
    pub fn got(&self) -> Vec<Input> {
        self.0.lock().unwrap().clone()
    }
}

/// A sink that drops what it is handed.
#[derive(Default)]
pub struct Quiet;

impl Sink for Quiet {
    fn input(&self, _: Input) {}
}

/// The text of a file of the pages, as the Interface keeps it: what a test
/// compares industry's own words and addresses with.
pub fn page_file(name: &str) -> String {
    let path = std::path::Path::new(workshop::ASSETS_DIR).join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The code in the frame page's script.
pub fn code_in(page: &str) -> String {
    let at = page.find("{code:\"").expect("a code in the page") + "{code:\"".len();
    page[at..at + 64].to_owned()
}

pub fn frame_path(origin: &str, challenge: &str) -> String {
    format!(
        "/auth/frame?origin={}&challenge={challenge}",
        workshop_auth::form(origin)
    )
}

/// The made-up GitHub app's key, the one fixture both the made-up
/// sign-in sites and the served programs' app-key secret read.
pub fn app_key_pem() -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../github-client/tests/fixtures/test-app-key.pem"),
    )
    .unwrap()
}

/// The made-up GitHub apps the sign-in arms answer against, as web.rs's
/// own tests do: one site per origin in `origins`, with the token
/// exchange pointed at a closed port so GitHub is never reached and a
/// callback cannot finish. Returns the sites, the `People` their tokens
/// are held for, and the dirs they live in.
pub fn made_up_sign_ins(
    origins: &[&str],
) -> (
    std::collections::BTreeMap<String, Arc<dyn tehas_ports::Site>>,
    github_client::ports::People,
    Vec<testing::TestDir>,
) {
    let pem = app_key_pem();
    let people = github_client::ports::People::new();
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://127.0.0.1:{}", l.local_addr().unwrap().port())
    };
    let mut sites: std::collections::BTreeMap<String, Arc<dyn tehas_ports::Site>> =
        std::collections::BTreeMap::new();
    let mut dirs = Vec::new();
    for origin in origins {
        let dir = testing::TestDir::new("route-snapshots-signin");
        let site = github_client::ports::Program::new(dir.path())
            .person_site(
                "industry-workshop-test",
                REPO,
                github_client::app::App {
                    id: 1,
                    pem: pem.clone(),
                },
                Some(&closed),
                None,
                &people,
                Some(github_client::ports::SignInClient {
                    web: "https://github.example.org".into(),
                    exchange: closed.clone(),
                    id: "client-id".into(),
                    secret: tehas_ports::Secret::new("client-secret"),
                    callback: workshop_auth::callback(origin),
                }),
            )
            .unwrap();
        sites.insert((*origin).to_owned(), site);
        dirs.push(dir);
    }
    (sites, people, dirs)
}

pub fn item(issue: u64, state: State) -> Item {
    Item {
        issue,
        title: format!("Issue {issue}"),
        state,
    }
}

pub fn seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .try_into()
        .unwrap()
}

pub fn seconds_now() -> i64 {
    net::now()
}

/// The fields of `base` with a `pad` string whose size makes the
/// serialized body exactly `want` bytes. The size gates refuse only past
/// their cap, so a boundary test needs the exact count: the cap passes
/// and the cap and one is refused, where an estimate past the cap would
/// also pass a gate that had slipped.
pub fn padded(mut base: Value, want: usize) -> Value {
    base["pad"] = json!("");
    let room = want - base.to_string().len();
    base["pad"] = json!("x".repeat(room));
    assert_eq!(base.to_string().len(), want, "the pad math");
    base
}
