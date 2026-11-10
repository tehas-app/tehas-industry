//! `industry-engineer` itself: its settings and secrets fail closed, and a
//! pass reads GitHub as the workshop's App and the factory over MCP.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::json;
use testing::TestDir;

#[path = "../../workshop/tests/fake_github/mod.rs"]
mod fake_github;
#[path = "../../mcp/tests/fake/mod.rs"]
mod fake_mcp;

const PEM: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");

const INDUSTRY: &str = r#"
[github]
app_id = 123456

[backend]
kind = "incus"
user = "tehas"
platform = "git@github.com:acme/tehas.git"

[pool.main]
ceiling = 4
servers = [{ url = "http://fleet.example/v1" }]

[size.small]
cpus = 4
memory_gib = 8
concurrency = 1

[gateway]
listen = "192.0.2.1:8480"
url = "http://192.0.2.1:8480/"

[workshop]
listen = "0.0.0.0:8490"
factories = ["acme-web"]
pass_minutes = 10
app_id = 123456
installation = 7890123
login = "acme-millwright[bot]"
model = "qwen3.8-flash-next"
pool = "main"

[engineer]
score_model = "arex-2"
check_model = "qwen3.8-flash-next"
pool = "main"
"#;

const MODELS: &str = r#"{"providers":{"fleet":{"baseUrl":"http://x/v1","apiKey":"$TEHAS_MODEL_KEY_GATEWAY","models":[{"id":"qwen3.8-flash-next","contextWindow":262144},{"id":"arex-2"}]}}}"#;

const FACTORY: &str = "tag = \"v0.8.0\"\npool = \"main\"\nsize = \"small\"\npriority = \"high\"\n";

const ENV: &str = "TEHAS_REPO=acme/acme-web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=fleet\nPI_ENSEMBLE_SUBAGENT_MODEL=qwen3.8-flash-next\n\
TEHAS_MILLWRIGHT_LOGIN=acme-millwright[bot]\nTEHAS_GITHUB_APP_ID=1\nTEHAS_GITHUB_APP_INSTALLATION=2\n\
TEHAS_BOT_LOGIN=tehas-bot[bot]\n";

/// A settings folder for acme-web, whose MCP server is at `mcp`, and a
/// secrets folder with the App's key and acme-web's MCP key.
struct Setup {
    dir: TestDir,
}

impl Setup {
    fn new(mcp: &str) -> Setup {
        let dir = TestDir::new("engineer-program");
        let write = |path: &str, text: &str| {
            let p = dir.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        write("settings/industry.toml", INDUSTRY);
        write("settings/models.json", MODELS);
        write("settings/factories/acme-web/factory.toml", FACTORY);
        write("settings/factories/acme-web/instance.env", ENV);
        write(
            "settings/factories/acme-web/millwright.env",
            &format!("MW_REPO=acme/acme-web\nMW_ADAPTER=tehas\nMW_MCP_URL={mcp}\n"),
        );
        write("settings/factories/acme-web/millwright.md", "Notes.\n");
        let s = Setup { dir };
        s.secret("INDUSTRY_WORKSHOP_APP_KEY", PEM);
        s.secret(&settings::mcp_key_env("acme-web"), fake_mcp::KEY);
        s
    }

    fn secret(&self, name: &str, value: &str) {
        let p = self.dir.join("secrets").join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, value).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn run(&self, verb: &str, github: Option<&str>) -> Output {
        let d: &Path = &self.dir;
        let mut c = Command::new(env!("CARGO_BIN_EXE_industry-engineer"));
        c.arg(verb)
            .arg("--settings")
            .arg(d.join("settings"))
            .arg("--state")
            .arg(d.join("state"))
            .arg("--secrets")
            .arg(d.join("secrets"));
        if let Some(g) = github {
            c.args(["--github-api", g]);
        }
        c.output().unwrap()
    }
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn check_says_what_it_would_read() {
    let s = Setup::new("http://127.0.0.1:9/mcp");
    let o = s.run("check", None);
    assert!(o.status.success(), "{}", text(&o));
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(
        out.contains("score_model arex-2 check_model qwen3.8-flash-next"),
        "{out}"
    );
    assert!(
        out.contains("factory acme-web repo acme/acme-web mcp http://127.0.0.1:9/mcp"),
        "{out}"
    );
}

#[test]
fn no_engineer_section_stops_it() {
    let s = Setup::new("http://127.0.0.1:9/mcp");
    let toml = s.dir.join("settings/industry.toml");
    let t = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, t.split("[engineer]").next().unwrap()).unwrap();
    let o = s.run("check", None);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("no [engineer]"), "{}", text(&o));
}

#[test]
fn a_missing_or_open_secret_stops_it() {
    let s = Setup::new("http://127.0.0.1:9/mcp");
    std::fs::remove_file(
        s.dir
            .join("secrets")
            .join(settings::mcp_key_env("acme-web")),
    )
    .unwrap();
    let o = s.run("check", None);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(
        text(&o).contains(&settings::mcp_key_env("acme-web")),
        "{}",
        text(&o)
    );

    let s = Setup::new("http://127.0.0.1:9/mcp");
    let key = s.dir.join("secrets/INDUSTRY_WORKSHOP_APP_KEY");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();
    let o = s.run("check", None);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("mode 600"), "{}", text(&o));
}

#[test]
fn a_bad_argument_is_64() {
    let o = Command::new(env!("CARGO_BIN_EXE_industry-engineer"))
        .arg("score")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(64));
}

#[test]
fn once_finds_a_merged_cycle_and_queues_it() {
    let url = "https://github.com/acme/acme-web/pull/9";
    let mcp = fake_mcp::start(fake_mcp::Script::default().tool(
        "factory_sessions",
        json!({"api": 1, "sessions": [
            {"id": "work-5-1", "kind": "work", "issue": 5, "prUrl": url,
             "started": "2099-01-01T00:00:00Z", "ended": "2099-01-01T01:00:00Z",
             "outcome": "finished"},
        ]}),
    ));
    let gh = fake_github::start(fake_github::Script::default());
    let s = Setup::new(&mcp.url);

    // The first pass starts the cursor now and finds nothing.
    let o = s.run("once", Some(&gh.url));
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        String::from_utf8_lossy(&o.stdout).contains("acme-web: merged 0 found 0"),
        "{}",
        text(&o)
    );

    gh.with(|script| fake_github::Script {
        pulls: vec![
            json!({"number": 9, "html_url": url, "head": {"ref": "feature/issue-5-x"},
                   "user": {"login": "acme-industry[bot]"},
                   "updated_at": "2099-01-01T02:00:00Z", "merged_at": "2099-01-01T01:30:00Z"}),
            json!({"number": 8, "html_url": "https://github.com/acme/acme-web/pull/8",
                   "head": {"ref": "release-bump"}, "user": {"login": "a-person"},
                   "updated_at": "2099-01-01T02:00:00Z", "merged_at": "2099-01-01T01:00:00Z"}),
        ],
        ..script
    });
    let o = s.run("once", Some(&gh.url));
    assert!(o.status.success(), "{}", text(&o));
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("acme-web: merged 2 found 1 queued 1"), "{out}");
    assert!(out.contains("queued: 1"), "{out}");
    // It only read GitHub.
    assert!(
        gh.requests()
            .iter()
            .all(|r| r.starts_with("GET ") || r.ends_with("/access_tokens")),
        "{:?}",
        gh.requests()
    );
    let asked: Vec<_> = mcp
        .seen()
        .iter()
        .filter(|s| s.body["params"]["name"] == "factory_sessions")
        .map(|s| s.body["params"]["arguments"].clone())
        .collect();
    assert_eq!(asked, [json!({"issue": 5, "kind": "work", "limit": 200})]);
    let mode = std::fs::metadata(s.dir.join("state/engineer.db"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn engineer_token_is_scoped() {
    // The engineer is an agent of the host: every token it mints is narrowed
    // to what an agent may do over the factory's repository, never the
    // installation's whole.
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let gh = fake_github::start(fake_github::Script::default());
    let s = Setup::new(&mcp.url);
    let o = s.run("once", Some(&gh.url));
    assert!(o.status.success(), "{}", text(&o));
    let want = github_app::Scope::agents(&["acme-web".to_owned()]).json();
    let bodies = gh.record.lock().unwrap().mint_bodies.clone();
    assert!(!bodies.is_empty(), "{:?}", gh.requests());
    assert!(bodies.iter().all(|(_, b)| *b == want), "{bodies:?}");
}
