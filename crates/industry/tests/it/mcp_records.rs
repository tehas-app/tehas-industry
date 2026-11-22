//! What the industry MCP server's `industry_schedule` and `industry_spend`
//! read (docs/mcp.md): the loop's snapshot and the gateway's records, one
//! factory at a time, and an error rather than an empty answer when a record
//! is not there. Nothing starts the server yet, so its two readers are
//! written here, of industry's own parts (`status::schedule` over the
//! snapshot, `usage_db::answer_at`), and held to the tools' samples.

use std::path::Path;

use chrono::{DateTime, TimeZone, Utc};
use gateway::records::{Record, Tokens};
use gateway::usage::Usage;
use industry::status::{Factory, Pool, STOPPED_AFTER, Snapshot};
use serde_json::Value;
use testing::TestDir;

/// `factory`'s place in the schedule, from the snapshot the loop left in its
/// state directory `state`, read at `now`. A snapshot that is not there or
/// does not read, and a factory it does not hold, are each an error and not
/// an empty answer: the loop has not decided anything for it yet.
fn schedule(state: &Path, factory: &str, now: DateTime<Utc>) -> Result<Value, String> {
    let snapshot = industry::load_status(state)?;
    let answer = industry::status::schedule(&snapshot, factory, now.timestamp())
        .ok_or_else(|| format!("{factory}: not in the loop's last snapshot"))?;
    serde_json::to_value(answer).map_err(|e| e.to_string())
}

/// `factory`'s token totals from the gateway's records file `records`, read
/// at `now`: `usage --json`'s answer. A records file that does not read is
/// an error, never a total of zero.
fn spend(records: &Path, factory: &str, now: DateTime<Utc>) -> Result<Value, String> {
    let answer = industry::usage_db::answer_at(records, now, factory)?;
    serde_json::to_value(answer).map_err(|e| e.to_string())
}

fn dir() -> TestDir {
    TestDir::new("industry-mcp-records")
}

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 1, 12, 0, 7).unwrap()
}

fn factory(name: &str, running: u32) -> Factory {
    Factory {
        name: name.to_owned(),
        priority: "normal".to_owned(),
        tag: "v0.9.0".to_owned(),
        installed: Some("v0.9.0".to_owned()),
        running,
        cycles: Some(0),
        plan: Some(true),
        why: Some("held for priority".to_owned()),
        held: 600,
        passed_over: true,
        waiting: Some(3),
        all_hands: Some(false),
        stuck: false,
        stuck_for: 0,
        blockers: Vec::new(),
        problem: None,
        limit_at: None,
        hold: None,
        analytics: None,
        versions: None,
        alerts: Vec::new(),
        refreshes: Default::default(),
    }
}

/// A turn written `age` seconds before `now`, with two factories in one pool
/// and the limit of the first set at the turn.
fn snapshot(age: i64) -> Snapshot {
    let at = now().timestamp() - age;
    let mut web = factory("acme-web", 0);
    web.limit_at = Some(at);
    Snapshot {
        at,
        pools: vec![Pool {
            name: "main".to_owned(),
            ceiling: 2,
            max_wait: 3600,
            factories: vec![web, factory("acme-api", 2)],
        }],
        liveness: Vec::new(),
        alerts: Vec::new(),
        features: Vec::new(),
        lines: Vec::new(),
        disk: None,
    }
}

#[test]
fn the_schedule_is_the_factory_s_row_of_the_last_turn_and_its_pool() {
    let d = dir();
    industry::save_status(d.path(), &snapshot(30)).unwrap();
    let at = now().timestamp() - 30;
    let got = schedule(d.path(), "acme-web", now()).unwrap();
    assert_eq!(got["at"], at);
    assert_eq!(got["age"], 30);
    assert_eq!(got["stopped"], false);
    assert_eq!(got["pool"]["name"], "main");
    assert_eq!(got["pool"]["ceiling"], 2);
    assert_eq!(got["pool"]["max_wait"], 3600);
    assert_eq!(got["pool"]["running"], 2, "the pool's slots, shared");
    let f = &got["row"];
    assert_eq!(f["name"], "acme-web");
    assert_eq!(f["priority"], "normal");
    assert_eq!(f["waiting"], 3);
    assert_eq!(f["all_hands"], false);
    assert_eq!(f["passed_over"], true, "the turn it takes with acme-api");
    assert_eq!(f["why"], "held for priority", "the decision's reason");
    assert_eq!(got["held_since"], at - 600);
    assert_eq!(
        got["limit_until"],
        at + i64::from(industry_loop::control::LIMIT_FOR),
        "a limit lasts LIMIT_FOR from when it was set"
    );
    assert_eq!(got["limit_expired"], false);
    // The other factory's row is not in the answer.
    assert!(!got.to_string().contains("acme-api"), "{got}");

    let other = schedule(d.path(), "acme-api", now()).unwrap();
    assert_eq!(other["limit_until"], serde_json::Value::Null, "never set");
    assert_eq!(other["limit_expired"], false);
}

#[test]
fn a_stopped_loop_says_so_and_its_limit_has_run_out() {
    let d = dir();
    industry::save_status(d.path(), &snapshot(STOPPED_AFTER + 1)).unwrap();
    let got = schedule(d.path(), "acme-web", now()).unwrap();
    assert_eq!(got["stopped"], true);
    assert_eq!(got["limit_expired"], true, "{got}");
}

#[test]
fn no_snapshot_and_a_factory_it_does_not_hold_are_errors() {
    let d = dir();
    let err = schedule(d.path(), "acme-web", now()).unwrap_err();
    assert!(err.contains("has the loop run here"), "{err}");
    industry::save_status(d.path(), &snapshot(30)).unwrap();
    let err = schedule(d.path(), "acme-new", now()).unwrap_err();
    assert!(err.contains("acme-new"), "{err}");
}

fn line(caller: &str, tokens: Tokens) -> String {
    let line = serde_json::to_string(&Record {
        time: now(),
        caller: caller.to_owned(),
        project: None,
        issue: None,
        pool: "main".to_owned(),
        model: Some("m".to_owned()),
        status: 200,
        stream: false,
        tokens,
        ended: None,
    })
    .unwrap();
    format!("{line}\n")
}

fn counted(input: u64) -> Tokens {
    Tokens::Counted(Usage {
        input,
        output: 1,
        cached: None,
    })
}

#[test]
fn the_spend_is_the_factory_s_hours_and_days_with_unknown_usage_counted() {
    let d = dir();
    let records = d.path().join("records.jsonl");
    std::fs::write(
        &records,
        [
            line("acme-web", counted(100)),
            line("acme-web", Tokens::Unknown { reason: None }),
            line("acme-api", counted(7)),
        ]
        .concat(),
    )
    .unwrap();
    let got = spend(&records, "acme-web", now()).unwrap();
    for span in ["hours", "days"] {
        let rows: Vec<&serde_json::Value> = got[span]
            .as_array()
            .unwrap()
            .iter()
            .filter(|g| g["person"] == "-" && g["issue"].is_null())
            .collect();
        assert_eq!(rows.len(), 1, "{span}: {got}");
        let row = rows[0];
        assert_eq!(row["factory"], "acme-web");
        assert_eq!(row["pool"], "main");
        assert_eq!(row["model"], "m");
        assert_eq!(row["requests"], 2, "{span}");
        assert_eq!(row["unknown"], 1, "{span}: an unread usage is not zero");
        assert_eq!(row["input"], 100, "{span}");
    }
    assert!(!got.to_string().contains("acme-api"), "{got}");
}

#[test]
fn a_records_file_that_does_not_read_is_an_error_not_a_zero() {
    let d = dir();
    let records = d.path().join("records.jsonl");
    std::fs::create_dir(&records).unwrap();
    assert!(spend(&records, "acme-web", now()).is_err());
    let gone = d.path().join("no-such-dir/records.jsonl");
    let err = spend(&gone, "acme-web", now()).unwrap_err();
    assert!(err.contains("no state directory"), "{err}");
}

/// A caller key the server takes: 32 characters or more of `A-Za-z0-9_-`.
const CALLER: &str = "callerkey-0123456789abcdef0123456789";

/// The industry MCP server with the two readers above, over the
/// snapshot and the records file in `d`, read at `now()`. The factory's own
/// server is never asked, so its URL is one nothing answers.
async fn server(d: &TestDir) -> mcp::Client {
    use mcp::server::{Config, FactorySecrets, Records, Server};
    use std::sync::Arc;
    let state = d.path().to_owned();
    let records_file = d.path().join("records.jsonl");
    let records = Records {
        schedule: Arc::new(move |name: &str| schedule(&state, name, now())),
        spend: Arc::new(move |name: &str| spend(&records_file, name, now())),
    };
    let options = settings::McpOptions {
        listen: "127.0.0.1:0".parse().unwrap(),
        key_env: "INDUSTRY_GATEWAY_KEY_MCP_CALLER".to_owned(),
        factories: vec!["acme-web".to_owned()],
    };
    let config = Config::from_options(
        &options,
        |_| Some(CALLER.to_owned()),
        |_| {
            Some(FactorySecrets::new(
                "http://127.0.0.1:9/mcp".to_owned(),
                "factorykey".to_owned(),
            ))
        },
        serde_json::json!({}),
        records,
    )
    .unwrap();
    let listener = tokio::net::TcpListener::bind(config.listen())
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(Arc::new(Server::new(config)).serve(listener));
    mcp::Client::new(&format!("http://{addr}/mcp"), CALLER.to_owned()).unwrap()
}

/// A file of `api/mcp/`.
fn api_mcp(name: &str) -> serde_json::Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../api/mcp/");
    let text = std::fs::read_to_string(format!("{path}{name}")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// What the server's `industry_schedule` and `industry_spend` answer from
/// the real readers is valid under each tool's schema, and is the sample
/// beside it, so the sample is an answer and not a hand-written one.
#[tokio::test]
async fn the_server_s_schedule_and_spend_are_their_samples_and_valid_under_their_schemas() {
    let d = dir();
    industry::save_status(d.path(), &snapshot(30)).unwrap();
    std::fs::write(
        d.path().join("records.jsonl"),
        [
            line("acme-web", counted(100)),
            line("acme-web", Tokens::Unknown { reason: None }),
            line("acme-api", counted(7)),
        ]
        .concat(),
    )
    .unwrap();
    let client = server(&d).await;
    for tool in ["industry_schedule", "industry_spend"] {
        let got = client
            .call(tool, serde_json::json!({"factory": "acme-web"}))
            .await
            .unwrap();
        let schema = api_mcp(&format!("{tool}.schema.json"));
        let errors = testing::schema::check(&schema, &got);
        assert!(errors.is_empty(), "{tool}: {errors:#?}\n{got:#}");
        assert_eq!(got["factory"], "acme-web", "{tool}");
        assert_eq!(got["api"], 1, "{tool}");
        assert_eq!(
            got,
            api_mcp(&format!("{tool}.sample.json")),
            "{tool}: {got:#}"
        );
    }
}

/// A factory's request names its issue, and the gateway keeps `0` as an
/// issue number as it keeps any other (gateway `zero_is_an_issue_number`).
/// What the server answers for such records, groups and `by_issue` with
/// those numbers, is still valid under the spend schema.
#[tokio::test]
async fn the_server_s_spend_of_issues_zero_included_is_valid_under_its_schema() {
    let d = dir();
    industry::save_status(d.path(), &snapshot(30)).unwrap();
    let on = |issue: u64| {
        let mut l: serde_json::Value = serde_json::from_str(&line("acme-web", counted(5))).unwrap();
        l["issue"] = serde_json::json!(issue);
        format!("{l}\n")
    };
    std::fs::write(
        d.path().join("records.jsonl"),
        [on(0), on(101), line("acme-web", counted(9))].concat(),
    )
    .unwrap();
    let got = server(&d)
        .await
        .call("industry_spend", serde_json::json!({"factory": "acme-web"}))
        .await
        .unwrap();
    let issues: Vec<&serde_json::Value> = got["hours"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| &g["issue"])
        .collect();
    assert!(issues.contains(&&serde_json::json!(0)), "{got:#}");
    assert!(issues.contains(&&serde_json::json!(101)), "{got:#}");
    let errors = testing::schema::check(&api_mcp("industry_spend.schema.json"), &got);
    assert!(errors.is_empty(), "{errors:#?}\n{got:#}");
}
