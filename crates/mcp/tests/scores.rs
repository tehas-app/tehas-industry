//! `failing-scores` run as the command: it answers from the engineer's
//! store, through the settings, and asks no factory's server. The store
//! here is made with the columns the verb reads; the engineer's own tests
//! check that the store it writes reads back the same way.

use std::path::Path;
use std::process::{Command, Output};

use rusqlite::{Connection, params};
use serde_json::Value;
use testing::TestDir;

const INDUSTRY: &str = r#"
[github]
app_id = 123456

[backend]
kind = "incus"
user = "tehas"

[pool.main]
ceiling = 1
servers = [{ url = "http://192.0.2.1:8480", token_env = "INDUSTRY_MODEL_TOKEN_MAIN" }]

[size.small]
cpus = 4
memory_gib = 16
concurrency = 1

[gateway]
listen = "192.0.2.1:8480"
url = "http://192.0.2.1:8480"

[workshop]
listen = "0.0.0.0:8490"
factories = ["acme-api"]
pass_minutes = 10
app_id = 123456
installation = 7890123
login = "acme-millwright[bot]"
model = "small-model"
pool = "main"

[millwright]
login = "acme-millwright"
model = "small-model"
pool = "main"
tickets = "TICKETS"
factories = ["acme-web"]
"#;

const ENGINEER: &str = r#"
[engineer]
score_model = "small-model"
check_model = "check-model"
pool = "main"
"#;

/// A settings directory with two factories, of which millwright decides for
/// `acme-web` alone and the workshop runs `acme-api`, with `[engineer]` when `engineer` says so.
fn settings_dir(name: &str, engineer: bool) -> TestDir {
    let dir = TestDir::new(&format!("industry-mcp-scores-{name}"));
    let tickets = dir.join("tickets.db").display().to_string();
    let mut toml = INDUSTRY.replace("TICKETS", &tickets);
    if engineer {
        toml.push_str(ENGINEER);
    }
    std::fs::write(dir.join("industry.toml"), toml).unwrap();
    std::fs::write(
        dir.join("models.json"),
        r#"{"providers":{"fleet":{"baseUrl":"http://192.0.2.1:8480/v1","apiKey":"$TEHAS_MODEL_KEY_FLEET","models":[{"id":"small-model","contextWindow":262144},{"id":"check-model"}]}}}"#,
    )
    .unwrap();
    // The workshop runs acme-api's millwright as its App, and millwright
    // decides for acme-web with its own login.
    for (f, login) in [
        ("acme-web", "acme-millwright"),
        ("acme-api", "acme-millwright[bot]"),
    ] {
        let at = dir.join(format!("factories/{f}"));
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(
            at.join("instance.env"),
            format!(
                "TEHAS_REPO=acme/{f}\nTEHAS_CONTROL_ISSUE=1\n\
                 TEHAS_ALLOWED_LABELERS=alice\nTEHAS_LOGIN=acme-bot\n\
                 TEHAS_MILLWRIGHT_LOGIN={login}\n\
                 PI_ENSEMBLE_SUBAGENT_PROVIDER=fleet\n\
                 PI_ENSEMBLE_SUBAGENT_MODEL=small-model\n"
            ),
        )
        .unwrap();
        std::fs::write(
            at.join("factory.toml"),
            "tag = \"v0.5.0\"\npool = \"main\"\nsize = \"small\"\n",
        )
        .unwrap();
    }
    std::fs::write(
        dir.join("factories/acme-api/millwright.env"),
        "MW_REPO=acme/acme-api\nMW_ADAPTER=tehas\nMW_MCP_URL=http://192.0.2.1:8481\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("factories/acme-api/millwright.md"),
        "What the millwright knows of this factory.\n",
    )
    .unwrap();
    dir
}

/// A store with the engineer's columns: three failing, checked verbosity
/// scores of acme-web, one disputed, and three failing ones of acme-api,
/// which millwright does not decide for.
fn store(path: &Path) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE cycles (factory TEXT, pr INTEGER, issue INTEGER, url TEXT,
            merged_at INTEGER, found_at INTEGER, state TEXT, session TEXT, reason TEXT,
            waiting_since INTEGER, why_waiting TEXT, PRIMARY KEY (factory, pr));
         CREATE TABLE scores (factory TEXT, pr INTEGER, rubric TEXT, rubric_commit TEXT,
            label TEXT, score REAL, passed INTEGER, state TEXT, reason TEXT, evidence TEXT,
            score_model TEXT, check_model TEXT, context TEXT, run_seconds INTEGER,
            tokens INTEGER, scored_at INTEGER, PRIMARY KEY (factory, pr, rubric, rubric_commit));
         PRAGMA user_version = 1;",
    )
    .unwrap();
    let add = |factory: &str, pr: i64, state: &str| {
        db.execute(
            "INSERT INTO cycles VALUES (?1, ?2, ?3, '', ?4, 0, 'scored', NULL, NULL, NULL, NULL)",
            params![factory, pr, pr + 100, 1_793_577_600 + pr],
        )
        .unwrap();
        db.execute(
            "INSERT INTO scores VALUES (?1, ?2, 'Verbosity', 'abc', 'verbose', 0.2, 0, ?3,
                ?4, '[]', 'small-model', 'check-model', '{}', ?5, ?6, 0)",
            params![
                factory,
                pr,
                state,
                format!("Verbosity: verbose. Cycle {pr}."),
                pr * 60,
                pr * 1000
            ],
        )
        .unwrap();
    };
    for pr in 1..=3 {
        add("acme-web", pr, "checked");
        add("acme-api", pr + 10, "checked");
    }
    add("acme-web", 4, "disputed");
}

fn run(dir: &TestDir, args: &[&str], db: Option<&Path>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_industry-mcp"));
    cmd.args(args)
        .env_remove("MW_MCP_URL")
        .env_remove("MW_MCP_KEY_FILE")
        .env_remove("MW_TICKETS_DB")
        .env("MW_SETTINGS_DIR", dir.path());
    match db {
        Some(p) => cmd.env("MW_ENGINEER_DB", p),
        None => cmd.env_remove("MW_ENGINEER_DB"),
    };
    cmd.output().unwrap()
}

fn lines(out: &Output) -> Vec<Value> {
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn failing_scores_of_the_allowed_factories_come_as_one_group() {
    let dir = settings_dir("group", true);
    let db = dir.join("engineer.db");
    store(&db);
    let out = lines(&run(&dir, &["failing-scores"], Some(&db)));
    assert_eq!(out.len(), 1, "{out:?}");
    let g = &out[0];
    assert_eq!(g["rubric"], "Verbosity");
    assert_eq!(g["label"], "verbose");
    // The disputed one is left out, and acme-api is not millwright's.
    assert_eq!(g["cycles"], 3);
    assert_eq!(g["run_seconds"], 360);
    assert_eq!(g["tokens"], 6000);
    assert_eq!(g["factories"], serde_json::json!(["acme-web"]));
    assert_eq!(g["shown"][0]["pr"], 3);
    assert_eq!(g["shown"][0]["issue"], 103);
    assert_eq!(g["shown"][0]["reason"], "Verbosity: verbose. Cycle 3.");

    let one = lines(&run(
        &dir,
        &["failing-scores", "--repo", "acme-web"],
        Some(&db),
    ));
    assert_eq!(one, out);
}

#[test]
fn a_factory_the_settings_do_not_allow_is_refused() {
    let dir = settings_dir("refused", true);
    let db = dir.join("engineer.db");
    store(&db);
    let out = run(&dir, &["failing-scores", "--repo", "acme-api"], Some(&db));
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("allow acme-web"));
    assert_eq!(out.stdout, Vec::<u8>::new());
}

#[test]
fn without_engineer_nothing_is_scored_and_it_says_so() {
    let dir = settings_dir("noengineer", false);
    let db = dir.join("engineer.db");
    store(&db);
    let out = run(&dir, &["failing-scores"], Some(&db));
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("no [engineer]"));
    assert_eq!(out.stdout, Vec::<u8>::new());
}

#[test]
fn a_store_that_is_not_there_or_not_a_store_fails() {
    let dir = settings_dir("nostore", true);
    let missing = dir.join("missing.db");
    let out = run(&dir, &["failing-scores"], Some(&missing));
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("has industry-engineer run?"));
    assert!(!missing.exists(), "the verb made a store");

    let blank = dir.join("blank.db");
    Connection::open(&blank)
        .unwrap()
        .execute_batch("CREATE TABLE t (x INTEGER);")
        .unwrap();
    let out = run(&dir, &["failing-scores"], Some(&blank));
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("no schema"));
}

#[test]
fn a_bad_flag_is_a_bad_argument() {
    let dir = settings_dir("bad", true);
    for args in [
        vec!["failing-scores", "--issue", "3"],
        vec!["failing-scores", "--kind", "retry"],
        vec!["failing-scores", "--repo", "Not A Name"],
        vec!["failing-scores", "--repo"],
    ] {
        let out = run(&dir, &args, None);
        assert_eq!(out.status.code(), Some(64), "{args:?}: {out:?}");
    }
}
