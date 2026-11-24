//! `industry-engineer` itself: its settings and secrets fail closed, and a
//! pass reads GitHub as the workshop's App through the adapter's site (its
//! GraphQL questions on the fake) and the factory over MCP, and scores what
//! it queued through the gateway.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use mcp::FactoryTool;
use serde_json::json;
use testing::TestDir;

use testing::{fake_github, fake_http, fake_mcp};

const PEM: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");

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
url = "GATEWAY"

[workshop]
listen = "0.0.0.0:8490"
factories = ["acme-web"]
pass_minutes = 10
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
TEHAS_GITHUB_APP_ID=1\n";

/// A settings folder for acme-web, whose MCP server is at `mcp`, and a
/// secrets folder with the App's key, the engineer's gateway key and
/// acme-web's MCP key.
struct Setup {
    dir: TestDir,
}

/// The engineer's key at the gateway.
const GATEWAY_KEY: &str = "engineer-gateway-key";

impl Setup {
    /// With a gateway nothing listens at.
    fn new(mcp: &str) -> Setup {
        Setup::with_gateway(mcp, "http://127.0.0.1:9/")
    }

    fn with_gateway(mcp: &str, gateway: &str) -> Setup {
        let dir = TestDir::new("engineer-program");
        let write = |path: &str, text: &str| {
            let p = dir.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        write(
            "settings/industry.toml",
            &INDUSTRY.replace("GATEWAY", gateway),
        );
        write("settings/models.json", MODELS);
        write("settings/factories/acme-web/factory.toml", FACTORY);
        write("settings/factories/acme-web/instance.env", ENV);
        write(
            "settings/factories/acme-web/millwright.env",
            &format!(
                "MW_REPO=acme/acme-web\nMW_ADAPTER=tehas\nMW_MCP_URL={mcp}\nMW_TRAITS=lang=rust\n"
            ),
        );
        write("settings/factories/acme-web/millwright.md", "Notes.\n");
        let s = Setup { dir };
        s.secret("INDUSTRY_GITHUB_APP_KEY", PEM);
        s.secret(settings::ENGINEER_GATEWAY_KEY, GATEWAY_KEY);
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
        out.contains(
            "factory acme-web repo acme/acme-web mcp http://127.0.0.1:9/mcp rubrics Efficiency, Redundant tests, Verbosity"
        ),
        "{out}"
    );
}

#[test]
fn check_says_a_component_the_app_is_not_installed_on() {
    // The App has no installation on `nobody`'s repositories on GitHub's
    // stand-in: findings about that component are not searched there,
    // and check says so before any pass.
    let gh = fake_github::start(fake_github::Script::default());
    let s = Setup::new("http://127.0.0.1:9/mcp");
    let env = s.dir.join("settings/factories/acme-web/millwright.env");
    let t = std::fs::read_to_string(&env).unwrap();
    std::fs::write(
        &env,
        format!("{t}MW_BACKLOG=acme/backlog\nMW_COMPONENTS=\"lone=nobody/lone none=-\"\n"),
    )
    .unwrap();
    let o = s.run("check", Some(&gh.url));
    assert!(o.status.success(), "{}", text(&o));
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(
        out.contains("factory acme-web findings to acme/backlog"),
        "{out}"
    );
    assert!(
        out.contains("factory acme-web component lone (nobody/lone) cannot be read by the App (")
            && out.contains("): its findings are not searched there"),
        "{out}"
    );
    assert!(!out.contains("component none"), "{out}");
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
    let key = s.dir.join("secrets/INDUSTRY_GITHUB_APP_KEY");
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

/// A stand-in gateway: a scoring question is answered with the first label
/// and pointer its schema allows, a check with `supported` for every piece.
/// Each answer costs 50 tokens.
fn gateway() -> fake_http::Fake {
    fake_http::start_with(|seen| {
        let body: serde_json::Value = serde_json::from_str(&seen.body).unwrap();
        let schema = &body["response_format"]["json_schema"]["schema"];
        let answer = if let Some(labels) = schema["properties"]["label"]["enum"].as_array() {
            let pointer =
                &schema["properties"]["evidence"]["items"]["properties"]["pointer"]["enum"][0];
            json!({"label": labels[0], "evidence": [
                {"pointer": pointer, "sentence": "The part shows it."}]})
        } else {
            let n = schema["properties"]["verdicts"]["minItems"]
                .as_u64()
                .unwrap();
            json!({"verdicts": vec!["supported"; n as usize]})
        };
        fake_http::Answer::new(
            200,
            json!({"choices": [{"message": {"content": answer.to_string()}}],
                   "usage": {"total_tokens": 50}})
            .to_string(),
        )
    })
}

const URL: &str = "https://github.com/acme/acme-web/pull/9";

/// A factory that ran issue 5 as `work-5-1`, which opened pull request 9.
fn factory() -> fake_mcp::Fake {
    fake_mcp::start(
        fake_mcp::Script::default()
            .tool(
                FactoryTool::Sessions.name(),
                json!({"api": 1, "sessions": [
                    {"id": "work-5-1", "kind": "work", "issue": 5, "prUrl": URL,
                     "started": "2099-01-01T00:00:00Z", "ended": "2099-01-01T01:00:00Z",
                     "outcome": "finished"},
                ]}),
            )
            .tool(
                FactoryTool::Session.name(),
                json!({"api": 1, "stale": false, "session": {
                    "id": "work-5-1", "kind": "work", "issue": 5, "outcome": "pr",
                    "seconds": 1800, "tehasVersion": "v0.25.6",
                    "steps": [{"step": "develop", "round": 1, "seconds": 1500}],
                    "roles": [{"role": "developer", "model": "qwen3.8-flash-next",
                               "input": 9000, "output": 1000}],
                    "logs": [{"file": "console", "bytes": 120}],
                }}),
            )
            .tool(
                FactoryTool::Log.name(),
                json!({"api": 1, "id": "work-5-1", "file": "console", "size": 40,
                       "offset": 0, "text": "cargo test\n12 passed\n"}),
            ),
    )
}

/// A merged pull request as the code host's GraphQL question gives it.
fn pull(number: u64, url: &str, head: &str, login: &str, merged_at: &str) -> serde_json::Value {
    json!({"number": number, "title": format!("Change {number}"), "state": "MERGED",
           "isDraft": false, "isCrossRepository": false,
           "headRefName": head, "headRefOid": "1111111111111111111111111111111111111111",
           "baseRefName": "main", "baseRefOid": "2222222222222222222222222222222222222222",
           "createdAt": "2099-01-01T00:30:00Z", "updatedAt": "2099-01-01T02:00:00Z",
           "mergedAt": merged_at, "closedAt": merged_at, "lastEditedAt": null,
           "additions": 40, "deletions": 2, "changedFiles": 1,
           "mergeable": "UNKNOWN", "mergeStateStatus": "UNKNOWN",
           "url": url, "authorAssociation": "NONE",
           "author": {"__typename": "Bot", "login": login, "databaseId": 7},
           "editor": null, "mergedBy": null,
           "mergeCommit": {"oid": "3333333333333333333333333333333333333333"},
           "labels": {"totalCount": 0, "nodes": []},
           "closingIssuesReferences": {"totalCount": 0, "nodes": []}})
}

/// A list of GitHub's GraphQL answers, all on one page.
fn page(nodes: Vec<serde_json::Value>) -> serde_json::Value {
    json!({"totalCount": nodes.len(),
           "pageInfo": {"hasNextPage": false, "endCursor": null},
           "nodes": nodes})
}

/// GitHub with pull request 9 merged, and a person's release bump: the
/// merged list, and pull request 9 read whole with its file and a review's
/// note on it.
fn merged(gh: &fake_github::Fake) {
    let mut nine = pull(
        9,
        URL,
        "feature/issue-5-x",
        "acme-industry",
        "2099-01-01T01:30:00Z",
    );
    nine["title"] = json!("Add the export button");
    let mut whole = nine.clone();
    whole["body"] = json!("Adds the export button. Tested with cargo test.");
    whole["files"] = page(vec![
        json!({"path": "src/export.rs", "additions": 40, "deletions": 2}),
    ]);
    whole["reviews"] = page(vec![json!({
        "id": "PRR_1", "databaseId": 1, "state": "COMMENTED", "body": "",
        "submittedAt": "2099-01-01T01:10:00Z", "createdAt": "2099-01-01T01:10:00Z",
        "author": {"__typename": "User", "login": "a-reviewer", "databaseId": 11},
        "comments": page(vec![json!({
            "databaseId": 21, "path": "src/export.rs", "body": "Fine.",
            "author": {"__typename": "User", "login": "a-reviewer", "databaseId": 11}})]),
    })]);
    whole["comments"] = page(Vec::new());
    gh.with(|script| fake_github::Script {
        pull_requests: vec![
            nine,
            pull(
                8,
                "https://github.com/acme/acme-web/pull/8",
                "release-bump",
                "a-person",
                "2099-01-01T01:00:00Z",
            ),
        ],
        pull_request: whole,
        ..script
    });
}

#[test]
fn once_finds_a_merged_cycle_and_scores_it() {
    let mcp = factory();
    let gh = fake_github::start(fake_github::Script::default());
    let gw = gateway();
    let s = Setup::with_gateway(&mcp.url, &gw.url);

    // The first pass starts the cursor now and finds nothing.
    let o = s.run("once", Some(&gh.url));
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        String::from_utf8_lossy(&o.stdout).contains("acme-web: merged 0 found 0"),
        "{}",
        text(&o)
    );

    merged(&gh);
    let o = s.run("once", Some(&gh.url));
    assert!(o.status.success(), "{}", text(&o));
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("acme-web: merged 2 found 1 queued 1"), "{out}");
    assert!(out.contains("scored 1 unscored 0"), "{out}");
    assert!(out.contains("scored: 1"), "{out}");
    // It only read GitHub: every request but its token mints is a REST
    // read or a GraphQL request, and no GraphQL request is a mutation.
    let mints = gh.record.lock().unwrap().mint_bodies.len();
    let writes = gh
        .requests()
        .iter()
        .filter(|r| !r.starts_with("GET "))
        .count();
    assert_eq!(writes, mints + gh.questions(), "{:?}", gh.requests());
    assert!(gh.questions() > 0 && gh.mutations().is_empty());
    // One page of the issue's runs, the session, and the log twice: its size,
    // then its tail. What each call carries is mcp's to pin (tests/it/reads.rs).
    let calls = |tool: FactoryTool| {
        mcp.seen()
            .iter()
            .filter(|s| s.body["params"]["name"] == tool.name())
            .count()
    };
    assert_eq!(calls(FactoryTool::Sessions), 1);
    assert_eq!(calls(FactoryTool::Session), 1);
    assert_eq!(calls(FactoryTool::Log), 2);
    // Three rubrics, each scored and checked, under the engineer's key, in
    // the settings' pool.
    let calls = gw.seen();
    assert_eq!(calls.len(), 6);
    for c in &calls {
        assert_eq!(c.path, "/main/v1/chat/completions");
        assert_eq!(
            c.header("authorization"),
            Some(format!("Bearer {GATEWAY_KEY}").as_str())
        );
    }
    let models: Vec<String> = calls
        .iter()
        .map(|c| {
            let b: serde_json::Value = serde_json::from_str(&c.body).unwrap();
            b["model"].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(models.iter().filter(|m| *m == "arex-2").count(), 3);
    assert_eq!(
        models.iter().filter(|m| *m == "qwen3.8-flash-next").count(),
        3
    );
    let first: serde_json::Value = serde_json::from_str(&calls[0].body).unwrap();
    let ask = first["messages"][0]["content"].as_str().unwrap();
    assert!(ask.contains("Adds the export button"), "{ask}");
    assert!(ask.contains("12 passed"), "{ask}");

    // Scored once: the next pass asks no model.
    let o = s.run("once", Some(&gh.url));
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(gw.seen().len(), 6);

    let mode = std::fs::metadata(s.dir.join("state/engineer.db"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_model_down_leaves_the_cycle_queued_and_fails_the_pass() {
    let mcp = factory();
    let gh = fake_github::start(fake_github::Script::default());
    let s = Setup::new(&mcp.url);
    assert!(s.run("once", Some(&gh.url)).status.success());
    merged(&gh);
    let o = s.run("once", Some(&gh.url));
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let out = text(&o);
    assert!(out.contains("scoring stopped"), "{out}");
    assert!(out.contains("queued: 1"), "{out}");
}

#[test]
fn a_merged_pull_without_a_merge_commit_is_read_and_the_cursor_moves() {
    // GitHub's schema lets a merged pull request's merge commit be null.
    // The engineer decides by branch and author, never by the merge
    // commit, so such a pull request is read as merged with none, its
    // cycle is found and scored, and the cursor moves past it.
    let mcp = factory();
    let gh = fake_github::start(fake_github::Script::default());
    let gw = gateway();
    let s = Setup::with_gateway(&mcp.url, &gw.url);
    assert!(s.run("once", Some(&gh.url)).status.success());
    merged(&gh);
    gh.with(|script| {
        let mut nodes = script.pull_requests.clone();
        nodes[0]["mergeCommit"] = json!(null);
        fake_github::Script {
            pull_requests: nodes,
            ..script
        }
    });
    let o = s.run("once", Some(&gh.url));
    assert!(o.status.success(), "{}", text(&o));
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("acme-web: merged 2 found 1 queued 1"), "{out}");
    assert!(out.contains("scored 1 unscored 0"), "{out}");
    // The cursor moved to the newest merge, 9's: 8 is behind it, and 9,
    // read again at the cursor, is kept once.
    let o = s.run("once", Some(&gh.url));
    assert!(o.status.success(), "{}", text(&o));
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("acme-web: merged 1 found 0"), "{out}");
}

#[test]
fn a_missing_gateway_key_or_a_bad_trait_stops_it() {
    let s = Setup::new("http://127.0.0.1:9/mcp");
    std::fs::remove_file(s.dir.join("secrets").join(settings::ENGINEER_GATEWAY_KEY)).unwrap();
    let o = s.run("check", None);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(
        text(&o).contains(settings::ENGINEER_GATEWAY_KEY),
        "{}",
        text(&o)
    );

    let s = Setup::new("http://127.0.0.1:9/mcp");
    let env = s.dir.join("settings/factories/acme-web/millwright.env");
    let t = std::fs::read_to_string(&env).unwrap();
    std::fs::write(&env, t.replace("lang=rust", "shape=blob")).unwrap();
    let o = s.run("check", None);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("MW_TRAITS"), "{}", text(&o));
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
    let want = github_client::app::Scope::agents(&["acme-web".to_owned()]).json();
    let bodies = gh.record.lock().unwrap().mint_bodies.clone();
    assert!(!bodies.is_empty(), "{:?}", gh.requests());
    assert!(bodies.iter().all(|(_, b)| *b == want), "{bodies:?}");
}
