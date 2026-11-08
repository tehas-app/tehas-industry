#[path = "../../mcp/tests/fake/mod.rs"]
mod fake_mcp;

mod fake;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use concierge::config::Config;
use concierge::gate::{Rounds, Seen, State};
use concierge::github::{Anonymous, clean_words, gate_reserve, last_page};
use concierge::keeper::keep_gate;
use concierge::reach::{Facts, Kept, Live, OVERVIEW, STAGES, UNKNOWN_STAGE};
use concierge::store::Store;
use concierge::web::Log;
use fake_mcp::Script;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const F: &str = "acme-web";
const REPO_PATH: &str = "/repos/acme/web";
const ISSUE: &str = "/repos/acme/web/issues/12";
const COMMENTS: &str = "/repos/acme/web/issues/12/comments";
const FAR: Rounds = Rounds {
    every: 3600,
    soonest: 1,
};

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn status() -> Value {
    json!({
        "repo": "acme/web",
        "paused": false,
        "planning": 1,
        "stale": false,
        "queue": {"inLine": 2, "building": 1, "review": 0, "stopped": 1, "time": "t"},
        "status": "warn",
        "output": "the output of a health check",
        "limit": {"state": "ok"},
        "cycles": [{"issue": 9, "running": true}],
        "demand": {"waiting": 1},
    })
}

fn issues() -> Value {
    json!({
        "api": 1,
        "queued": [{"number": 1, "title": "q"}],
        "planning": {"count": 1, "issues": [2]},
        "running": [{"number": 3}],
        "awaiting": [{"number": 4}],
        "stopped": [{"number": 5}],
        "completed": [{"number": 6}],
    })
}

fn dashboard_script() -> Script {
    Script::default()
        .tool("factory_status", status())
        .tool("factory_issues", issues())
}

fn config(mcp_url: &str) -> Config {
    serde_json::from_value(json!({
        "concierge": {
            "listen": "0.0.0.0:8491",
            "url": "https://concierge.example.org",
            "address_header": "cf-connecting-ip",
            "label": "Ask the concierge",
            "model": "a-model",
            "pool": "main",
            "app": null,
            "limits": {
                "tokens_per_day": 500000,
                "conversations_per_day": 100,
                "filed_per_day": 5,
                "messages_per_conversation": 12
            },
            "factories": {
                F: {
                    "repo": "acme/web",
                    "dashboard": "https://acme-web.example.org",
                    "mcp_url": mcp_url,
                    "managed": true
                }
            }
        },
        "gateway_url": "http://gateway.example.org:8490"
    }))
    .unwrap()
}

fn keys(key: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(F.to_owned(), key.to_owned())])
}

struct Setup {
    live: Live,
    github: fake::Fake,
    mcp: fake_mcp::Fake,
}

fn setup_with(script: Script, key: &str) -> Setup {
    let github = fake::start();
    github.set(REPO_PATH, 200, &json!({"private": false}));
    let mcp = fake_mcp::start(script);
    let live = Live::at(&config(&mcp.url), keys(key), Anonymous::new_at(&github.url)).unwrap();
    Setup { live, github, mcp }
}

fn setup() -> Setup {
    setup_with(dashboard_script(), fake_mcp::KEY)
}

async fn open() -> Setup {
    let s = setup();
    s.live.check(now()).await;
    assert!(matches!(s.live.state(F), State::Open { .. }));
    s
}

fn an_issue() -> Value {
    json!({
        "number": 12,
        "title": "A title",
        "state": "open",
        "labels": [{"name": "tehas:question"}, {"name": "bug"}],
        "body": "the body",
        "comments": 0,
        "user": {"login": "someone"},
    })
}

fn comment(n: u32) -> Value {
    json!({"user": {"login": format!("u{n}")}, "created_at": format!("t{n}"), "body": format!("c{n}")})
}

#[test]
fn clean_words_keeps_letters_digits_and_spaces() {
    assert_eq!(
        clean_words("repo:other/private x").as_deref(),
        Some("repoother private x")
    );
    let out = clean_words("a:b/c\"d (e) is:open").unwrap();
    for c in [':', '/', '"', '(', ')'] {
        assert!(!out.contains(c), "{out}");
    }
}

#[test]
fn clean_words_keeps_any_language() {
    assert_eq!(
        clean_words("käyttäjä näkymä").as_deref(),
        Some("käyttäjä näkymä")
    );
}

#[test]
fn clean_words_says_no_to_too_little_and_too_much() {
    assert_eq!(clean_words("a"), None);
    assert_eq!(clean_words(""), None);
    assert_eq!(clean_words(":/\""), None);
    assert_eq!(clean_words(&"a".repeat(81)), None);
    assert_eq!(clean_words("ab").as_deref(), Some("ab"));
    assert_eq!(clean_words(&"a".repeat(80)), Some("a".repeat(80)));
}

#[test]
fn clean_words_leaves_one_space_between_words() {
    assert_eq!(clean_words("  a \n\t b  ").as_deref(), Some("a b"));
}

#[test]
fn the_last_page_holds_the_last_five() {
    for n in 1..2000 {
        let (per, page) = last_page(n);
        assert!((1..=100).contains(&per), "{n}");
        let before = (page - 1) * per;
        let on_page = n - before;
        assert!(on_page <= per, "{n}");
        assert!(on_page >= n.min(5), "{n}");
    }
}

#[tokio::test]
async fn visibility_reads_what_github_says() {
    let github = fake::start();
    let a = Anonymous::new_at(&github.url);
    let answers = [
        (200, json!({"private": false}), Seen::Public),
        (
            200,
            json!({"private": false, "visibility": "public"}),
            Seen::Public,
        ),
        (200, json!({"private": true}), Seen::Private),
        (
            200,
            json!({"private": false, "visibility": "internal"}),
            Seen::Private,
        ),
        (404, json!({"message": "Not Found"}), Seen::Private),
        (200, json!({}), Seen::Unknown),
        (200, json!({"private": "false"}), Seen::Unknown),
        (500, json!({"private": false}), Seen::Unknown),
        (301, json!({"private": false}), Seen::Unknown),
    ];
    for (status, body, want) in answers {
        github.set(REPO_PATH, status, &body);
        assert_eq!(a.visibility("acme/web").await, want, "{status} {body}");
    }
}

#[tokio::test]
async fn an_answer_that_is_not_json_is_unknown() {
    let github = fake::start();
    github.set_raw(REPO_PATH, 200, "<html>", &[]);
    let a = Anonymous::new_at(&github.url);
    assert_eq!(a.visibility("acme/web").await, Seen::Unknown);
}

#[tokio::test]
async fn a_token_goes_to_no_plain_http_base_with_an_at() {
    for base in [
        "http://127.0.0.1@evil.example",
        "http://localhost:80@evil.example",
        "http://evil.example@127.0.0.1",
    ] {
        let a = Anonymous::new_at(base);
        let e = a.issue_as("acme/web", 1, Some("t")).await.unwrap_err();
        assert!(e.contains("not sent over plain http"), "{base}: {e}");
    }
}

#[tokio::test]
async fn nothing_listening_is_unknown() {
    let a = Anonymous::new_at("http://127.0.0.1:9");
    assert_eq!(a.visibility("acme/web").await, Seen::Unknown);
}

#[tokio::test]
async fn check_opens_a_public_factory_with_a_dashboard_key() {
    let s = setup();
    assert!(matches!(s.live.state(F), State::Closed { .. }));
    s.live.check(now()).await;
    assert!(matches!(s.live.state(F), State::Open { .. }));
}

#[tokio::test]
async fn a_full_key_closes_the_factory() {
    let s = setup_with(
        dashboard_script().tool("factory_log", json!({})),
        fake_mcp::KEY,
    );
    s.live.check(now()).await;
    assert!(matches!(s.live.state(F), State::Closed { .. }));
    // It is asked for nothing with a key that holds too much.
    let called: Vec<_> = s
        .mcp
        .methods()
        .into_iter()
        .filter(|m| m == "tools/call")
        .collect();
    assert!(called.is_empty());
}

#[tokio::test]
async fn a_key_the_server_refuses_stays_closed() {
    let s = setup_with(dashboard_script(), "wrong");
    s.live.check(now()).await;
    assert!(matches!(s.live.state(F), State::Closed { .. }));
}

#[tokio::test]
async fn another_factory_s_repo_closes_it() {
    let s = setup_with(
        dashboard_script().tool("factory_status", json!({"repo": "acme/other"})),
        fake_mcp::KEY,
    );
    s.live.check(now()).await;
    assert!(matches!(s.live.state(F), State::Closed { .. }));
}

#[tokio::test]
async fn the_gate_sees_a_new_scope_on_the_next_round() {
    let s = open().await;
    s.mcp.set(dashboard_script().tool("factory_log", json!({})));
    s.live.check(now()).await;
    assert!(matches!(s.live.state(F), State::Closed { .. }));
}

#[tokio::test]
async fn a_factory_with_no_key_is_refused_at_the_start() {
    let cfg = config("http://acme-web.example.org/mcp");
    assert!(Live::new(&cfg, BTreeMap::new()).is_err());
}

#[tokio::test]
async fn closed_factory_reads_nothing() {
    let s = setup();
    assert!(s.live.overview(F).await.is_err());
    assert!(s.live.issue(F, 12).await.is_err());
    assert!(s.live.search(F, "some words").await.is_err());
    assert!(s.github.seen().is_empty());
    assert!(s.mcp.seen().is_empty());
}

#[tokio::test]
async fn a_factory_not_served_is_closed() {
    let s = open().await;
    assert!(matches!(s.live.state("acme-site"), State::Closed { .. }));
    assert!(s.live.overview("acme-site").await.is_err());
}

#[tokio::test]
async fn private_closes_reads_and_what_was_kept() {
    let s = open().await;
    s.github.set(ISSUE, 200, &an_issue());
    s.live.issue(F, 12).await.unwrap();
    s.live.overview(F).await.unwrap();
    s.github.set(REPO_PATH, 200, &json!({"private": true}));
    s.live.check(now()).await;
    assert!(matches!(s.live.state(F), State::Closed { .. }));
    assert!(s.live.issue(F, 12).await.is_err());
    assert!(s.live.overview(F).await.is_err());
    // Back in the open it reads again: nothing of before was kept.
    s.github.set(REPO_PATH, 200, &json!({"private": false}));
    s.live.check(now()).await;
    let asked = s.github.asked(ISSUE);
    s.live.issue(F, 12).await.unwrap();
    assert_eq!(s.github.asked(ISSUE), asked + 1);
}

#[tokio::test]
async fn an_open_gate_no_one_checks_closes_by_itself() {
    // A round that stopped running must not leave the factory open.
    let s = setup();
    s.live.check(now() - 1801).await;
    assert!(matches!(s.live.state(F), State::Closed { .. }));
    assert!(s.live.overview(F).await.is_err());
}

#[tokio::test]
async fn recheck_private_closes() {
    let s = open().await;
    s.github.set(REPO_PATH, 200, &json!({"private": true}));
    assert!(matches!(
        s.live.recheck(F, now()).await,
        State::Closed { .. }
    ));
    assert!(matches!(s.live.state(F), State::Closed { .. }));
}

type Logs = Arc<Mutex<Vec<String>>>;

/// The keeper of `s.live`, with these rounds, and what it logs.
fn kept_gate(s: Setup, rounds: Rounds) -> (Arc<Live>, fake::Fake, Arc<Store>, Logs) {
    static NEXT: AtomicI64 = AtomicI64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("concierge-keeper-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Arc::new(Store::open(&dir.join("concierge.db")).unwrap());
    let live = Arc::new(s.live);
    let logs = Arc::new(Mutex::new(Vec::new()));
    let log: Log = {
        let logs = Arc::clone(&logs);
        Arc::new(move |line: &str| logs.lock().unwrap().push(line.to_owned()))
    };
    let factories = vec![F.to_owned()];
    tokio::spawn(keep_gate(
        Arc::clone(&live),
        Arc::clone(&store),
        factories,
        rounds,
        log,
    ));
    (live, s.github, store, logs)
}

/// How long a poll waits for its event before it calls the event a hang.
/// Shared runners can be slow, so this is wide; a passing test returns as
/// soon as the event comes and never waits it out.
const HANG: Duration = Duration::from_secs(30);

/// Polls `done` every 5 ms until it holds, and returns false only when it
/// still does not hold after `HANG`.
async fn until(mut done: impl FnMut() -> bool) -> bool {
    let deadline = std::time::Instant::now() + HANG;
    loop {
        if done() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn noted(store: &Store, open: bool) -> Value {
    let seen = until(|| store.gates().unwrap()[F]["open"] == json!(open)).await;
    let gates = store.gates().unwrap();
    assert!(seen, "the gate was not noted as {open}: {gates}");
    gates[F].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gate_a_recheck_closed_is_noted_and_logged_at_once() {
    let (live, github, store, logs) = kept_gate(setup(), FAR);
    noted(&store, true).await;
    github.set(REPO_PATH, 200, &json!({"private": true}));
    live.recheck(F, now()).await;
    assert_eq!(noted(&store, false).await["why"], "private");
    let logged = logs.lock().unwrap().join("|");
    assert!(logged.contains(&format!("{F} gate private")), "{logged}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_doubt_on_a_recheck_is_not_noted_as_a_close() {
    let (live, github, store, _logs) = kept_gate(setup(), FAR);
    noted(&store, true).await;
    github.set(REPO_PATH, 500, &json!({}));
    live.recheck(F, now()).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(store.gates().unwrap()[F]["open"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_past_the_allowance_opens_when_it_renews() {
    let s = setup();
    let reset = reset_in(2);
    s.github
        .set_raw(REPO_PATH, 403, "{}", &[("x-ratelimit-reset", &reset)]);
    let (live, github, store, _logs) = kept_gate(s, FAR);
    assert_eq!(noted(&store, false).await["why"], "unchecked");
    // What renews it is the answer, never the time.
    assert!(matches!(live.state(F), State::Closed { .. }));
    github.set(REPO_PATH, 200, &json!({"private": false}));
    assert!(
        until(|| matches!(live.state(F), State::Open { .. })).await,
        "no round came when the allowance renewed"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_round_at_the_reset_that_is_refused_stays_closed() {
    let s = setup();
    let reset = reset_in(2);
    s.github
        .set_raw(REPO_PATH, 403, "{}", &[("x-ratelimit-reset", &reset)]);
    let (live, github, _store, _logs) = kept_gate(s, FAR);
    assert!(
        until(|| github.asked(REPO_PATH) >= 2).await,
        "no second round"
    );
    assert!(matches!(live.state(F), State::Closed { .. }));
}

#[tokio::test]
async fn the_gate_knows_when_the_allowance_renews_only_when_told() {
    let s = setup();
    let reset = now() + 60;
    s.github.set_raw(
        REPO_PATH,
        403,
        "{}",
        &[("x-ratelimit-reset", &reset.to_string())],
    );
    s.live.check(now()).await;
    assert_eq!(s.live.renews(), Some(reset));

    s.github
        .set_raw(REPO_PATH, 429, "{}", &[("retry-after", "30")]);
    s.live.check(now()).await;
    let after = s.live.renews().unwrap() - now();
    assert!((28..=30).contains(&after), "{after}");

    s.github.set_raw(REPO_PATH, 403, "{}", &[]);
    s.live.check(now()).await;
    assert_eq!(s.live.renews(), None);

    s.github
        .set_raw(REPO_PATH, 403, "{}", &[("x-ratelimit-reset", "9999999999")]);
    s.live.check(now()).await;
    assert!(s.live.renews().unwrap() <= now() + 3600);

    s.github.set(REPO_PATH, 200, &json!({"private": false}));
    s.live.check(now()).await;
    assert_eq!(s.live.renews(), None);
}

#[tokio::test]
async fn a_tool_read_s_refusal_says_nothing_of_the_gate() {
    let s = open().await;
    let reset = reset_in(60);
    s.github
        .set_raw(ISSUE, 403, "{}", &[("x-ratelimit-reset", &reset)]);
    assert!(s.live.issue(F, 12).await.is_err());
    assert_eq!(s.live.renews(), None);
}

#[tokio::test]
async fn recheck_public_keeps_open_and_does_not_renew() {
    let s = open().await;
    let before = s.live.state(F);
    let asked = s.mcp.seen().len();
    assert_eq!(s.live.recheck(F, now() + 5).await, before);
    // Condition 1 only.
    assert_eq!(s.mcp.seen().len(), asked);
}

#[tokio::test]
async fn recheck_unknown_refuses_the_filing_and_leaves_the_reads() {
    let s = open().await;
    s.github.set(REPO_PATH, 500, &json!({}));
    assert!(matches!(
        s.live.recheck(F, now()).await,
        State::Closed { .. }
    ));
    assert!(matches!(s.live.state(F), State::Open { .. }));
}

#[tokio::test]
async fn recheck_does_not_open() {
    let s = setup();
    assert!(matches!(
        s.live.recheck(F, now()).await,
        State::Closed { .. }
    ));
    assert!(matches!(s.live.state(F), State::Closed { .. }));
}

#[tokio::test]
async fn overview_copies_by_name() {
    let s = open().await;
    let v = s.live.overview(F).await.unwrap();
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "paused",
            "planning",
            "queue",
            "repo",
            "source",
            "stale",
            "untrusted"
        ]
    );
    assert_eq!(v["queue"]["inLine"], 2);
    assert_eq!(v["untrusted"], true);
}

#[tokio::test]
async fn overview_gives_hold_when_tehas_does() {
    let mut with_hold = status();
    with_hold["hold"] = json!({"why": "slots", "text": "5 cycles are running"});
    let s = setup_with(
        Script::default().tool("factory_status", with_hold),
        fake_mcp::KEY,
    );
    s.live.check(now()).await;
    let v = s.live.overview(F).await.unwrap();
    assert_eq!(v["hold"]["why"], "slots");
}

#[tokio::test]
async fn issue_finds_its_stage() {
    let s = open().await;
    let stages = [
        (1, Some("queued")),
        (2, Some("planning")),
        (3, Some("running")),
        (4, Some("awaiting")),
        (5, Some("stopped")),
        (6, Some("completed")),
        (7, None),
    ];
    for (n, want) in stages {
        s.github
            .set(&format!("/repos/acme/web/issues/{n}"), 200, &an_issue());
        let v = s.live.issue(F, n).await.unwrap();
        assert_eq!(v["stage"].as_str(), want, "{n}");
        assert_eq!(v["untrusted"], true);
        assert!(v["source"].is_string());
    }
}

// Copied from tehas, console/mcp/src/tools.rs: `STAGES`, which names the
// lists `factory_issues` gives. A stage tehas adds reads as "unknown" here
// until this list and the test change with it.
#[test]
fn stages_are_the_ones_tehas_lists() {
    assert_eq!(
        STAGES,
        [
            "queued",
            "planning",
            "running",
            "awaiting",
            "stopped",
            "completed"
        ]
    );
}

// Copied from tehas, console/mcp/src/tools.rs: keys `status()` gives for
// `factory_status`. Only these go on to a visitor; a key tehas adds stays out
// until someone decides on it here.
#[test]
fn overview_keys_are_the_ones_chosen() {
    assert_eq!(
        OVERVIEW,
        ["paused", "planning", "queue", "stale", "hold", "repo"]
    );
}

#[tokio::test]
async fn an_issue_under_a_stage_not_known_is_unknown() {
    let mut with_new = issues();
    with_new["merging"] = json!([{"number": 8}]);
    let s = setup_with(
        dashboard_script().tool("factory_issues", with_new),
        fake_mcp::KEY,
    );
    s.live.check(now()).await;
    for (n, want) in [(8, Some(UNKNOWN_STAGE)), (3, Some("running")), (7, None)] {
        s.github
            .set(&format!("/repos/acme/web/issues/{n}"), 200, &an_issue());
        let v = s.live.issue(F, n).await.unwrap();
        assert_eq!(v["stage"].as_str(), want, "{n}");
        if want.is_none() {
            assert!(v["stage"].is_null(), "{n}");
        }
    }
}

#[tokio::test]
async fn issue_asks_all_stages_at_once() {
    let s = open().await;
    s.github.set(ISSUE, 200, &an_issue());
    s.live.issue(F, 12).await.unwrap();
    let asked: Vec<Value> = s
        .mcp
        .seen()
        .iter()
        .filter(|c| c.body["params"]["name"] == "factory_issues")
        .map(|c| c.body["params"]["arguments"].clone())
        .collect();
    assert_eq!(asked, [json!({})]);
}

#[tokio::test]
async fn issue_gives_its_fields() {
    let s = open().await;
    s.github.set(ISSUE, 200, &an_issue());
    let v = s.live.issue(F, 12).await.unwrap();
    assert_eq!(v["number"], 12);
    assert_eq!(v["title"], "A title");
    assert_eq!(v["state"], "open");
    assert_eq!(v["labels"], json!(["tehas:question", "bug"]));
    assert_eq!(v["body"], "the body");
    assert_eq!(v["pull_request"], false);
    assert_eq!(v["comments"], json!([]));
    // No comment is asked for when GitHub says there are none.
    assert_eq!(s.github.asked(COMMENTS), 0);
}

#[tokio::test]
async fn issue_cuts_body_and_comments() {
    let s = open().await;
    let mut issue = an_issue();
    issue["body"] = json!("ä".repeat(5000));
    issue["comments"] = json!(7);
    s.github.set(ISSUE, 200, &issue);
    let mut comments: Vec<Value> = (1..=7).map(comment).collect();
    comments[6]["body"] = json!("c".repeat(1500));
    s.github.set(COMMENTS, 200, &json!(comments));
    let v = s.live.issue(F, 12).await.unwrap();
    assert_eq!(v["body"].as_str().unwrap().chars().count(), 4000);
    let got = v["comments"].as_array().unwrap();
    assert_eq!(got.len(), 5);
    assert_eq!(got[0]["author"], "u3");
    assert_eq!(got[0]["at"], "t3");
    assert_eq!(got[0]["text"], "c3");
    assert_eq!(got[4]["author"], "u7");
    assert_eq!(got[4]["text"].as_str().unwrap().chars().count(), 1000);
}

#[tokio::test]
async fn an_issue_with_no_body_reads() {
    let s = open().await;
    let mut issue = an_issue();
    issue["body"] = Value::Null;
    s.github.set(ISSUE, 200, &issue);
    assert_eq!(s.live.issue(F, 12).await.unwrap()["body"], "");
}

#[tokio::test]
async fn pull_request_is_said() {
    let s = open().await;
    let mut issue = an_issue();
    issue["pull_request"] = json!({"url": "u"});
    s.github.set(ISSUE, 200, &issue);
    assert_eq!(s.live.issue(F, 12).await.unwrap()["pull_request"], true);
}

#[tokio::test]
async fn no_such_issue() {
    let s = open().await;
    let v = s.live.issue(F, 12).await.unwrap();
    assert_eq!(v["exists"], false);
    assert_eq!(v["number"], 12);
    assert_eq!(v["untrusted"], true);
    assert!(v["source"].is_string());
    assert!(v.get("title").is_none());
}

#[tokio::test]
async fn results_are_kept_a_minute() {
    let s = open().await;
    s.github.set(ISSUE, 200, &an_issue());
    s.github.set("/search/issues", 200, &json!({"items": []}));
    for _ in 0..3 {
        s.live.issue(F, 12).await.unwrap();
        s.live.overview(F).await.unwrap();
        s.live.search(F, "some words").await.unwrap();
    }
    assert_eq!(s.github.asked(ISSUE), 1);
    assert_eq!(s.github.asked("/search/issues"), 1);
    let status_calls = s
        .mcp
        .seen()
        .iter()
        .filter(|c| c.body["params"]["name"] == "factory_status")
        .count();
    // One for the gate, one for the overview.
    assert_eq!(status_calls, 2);
}

#[tokio::test]
async fn a_failure_is_not_kept() {
    let s = open().await;
    s.github.set(ISSUE, 500, &json!({}));
    assert!(s.live.issue(F, 12).await.is_err());
    s.github.set(ISSUE, 200, &an_issue());
    assert!(s.live.issue(F, 12).await.is_ok());
}

#[test]
fn kept_holds_a_value_for_60_seconds() {
    let mut k = Kept::default();
    k.put(F, "x", json!(1), 1000);
    assert_eq!(k.get(F, "x", 1059), Some(json!(1)));
    assert_eq!(k.get(F, "x", 1060), None);
    assert_eq!(k.get("other", "x", 1000), None);
}

#[test]
fn kept_drops_what_has_run_out() {
    let mut k = Kept::default();
    k.put(F, "x", json!(1), 1000);
    k.put(F, "y", json!(2), 2000);
    assert_eq!(k.len(), 1);
}

#[test]
fn kept_forgets_one_factory() {
    let mut k = Kept::default();
    k.put(F, "x", json!(1), 1000);
    k.put("other", "x", json!(2), 1000);
    k.forget(F);
    assert_eq!(k.get(F, "x", 1000), None);
    assert_eq!(k.get("other", "x", 1000), Some(json!(2)));
}

fn reset_in(secs: i64) -> String {
    (now() + secs).to_string()
}

#[tokio::test]
async fn rate_limited_waits_for_reset() {
    for status in [403, 429] {
        let s = open().await;
        let reset = reset_in(60);
        s.github.set_raw(
            ISSUE,
            status,
            "{\"message\": \"rate limited\"}",
            &[("x-ratelimit-reset", &reset)],
        );
        assert!(s.live.issue(F, 12).await.is_err());
        let seen = s.github.seen().len();
        s.github.set(ISSUE, 200, &an_issue());
        assert!(s.live.issue(F, 12).await.is_err());
        assert!(s.live.search(F, "some words").await.is_err());
        assert_eq!(s.github.seen().len(), seen);
    }
}

#[tokio::test]
async fn the_gate_asks_through_a_wait() {
    let s = open().await;
    let reset = reset_in(600);
    s.github
        .set_raw(ISSUE, 403, "{}", &[("x-ratelimit-reset", &reset)]);
    assert!(s.live.issue(F, 12).await.is_err());
    let asked = s.github.asked(REPO_PATH);
    assert!(matches!(s.live.recheck(F, now()).await, State::Open { .. }));
    assert_eq!(s.github.asked(REPO_PATH), asked + 1);
}

#[tokio::test]
async fn a_real_refusal_of_the_gate_stays_unknown() {
    let s = open().await;
    let reset = reset_in(600);
    s.github
        .set_raw(REPO_PATH, 403, "{}", &[("x-ratelimit-reset", &reset)]);
    let a = Anonymous::new_at(&s.github.url);
    assert_eq!(a.visibility("acme/web").await, Seen::Unknown);
    // A wait is doubt, not a yes: a filing is told closed.
    assert!(matches!(
        s.live.recheck(F, now()).await,
        State::Closed { .. }
    ));
    // The reads have 30 minutes, as for any answer that cannot be read.
    s.live.check(now()).await;
    assert!(matches!(s.live.state(F), State::Open { .. }));
}

fn low(left: &str, reset: &str) -> [(&'static str, String); 2] {
    [
        ("x-ratelimit-remaining", left.to_owned()),
        ("x-ratelimit-reset", reset.to_owned()),
    ]
}

fn set_low(s: &Setup, path: &str, body: &Value, left: &str, reset: &str) {
    let headers = low(left, reset);
    let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
    s.github.set_raw(path, 200, &body.to_string(), &headers);
}

#[test]
fn the_reserve_is_six_for_each_factory_and_four() {
    assert_eq!(gate_reserve(1), 10);
    assert_eq!(gate_reserve(3), 22);
}

#[tokio::test]
async fn tool_reads_stop_at_the_reserve() {
    let s = open().await;
    let reset = reset_in(600);
    set_low(&s, ISSUE, &an_issue(), "11", &reset);
    assert!(s.live.issue(F, 12).await.is_ok());
    let other = "/repos/acme/web/issues/13";
    set_low(&s, other, &an_issue(), "10", &reset);
    assert!(s.live.issue(F, 13).await.is_ok(), "11 left is above it");

    let seen = s.github.seen().len();
    assert!(s.live.issue(F, 14).await.is_err());
    assert!(s.live.search(F, "some words").await.is_err());
    assert_eq!(s.github.seen().len(), seen, "nothing was spent");

    s.live.check(now()).await;
    assert!(matches!(s.live.state(F), State::Open { .. }));
    assert_eq!(s.github.seen().len(), seen + 1, "the gate still asked");
}

#[tokio::test]
async fn the_reserve_grows_with_the_factories() {
    let mcp = fake_mcp::start(dashboard_script());
    let github = fake::start();
    let mut c = config(&mcp.url);
    let mut second = c.concierge.factories[F].clone();
    second.repo = "acme/site".to_owned();
    c.concierge.factories.insert("acme-site".to_owned(), second);
    let mut k = keys(fake_mcp::KEY);
    k.insert("acme-site".to_owned(), fake_mcp::KEY.to_owned());
    let live = Live::at(&c, k, Anonymous::new_at(&github.url)).unwrap();
    github.set(REPO_PATH, 200, &json!({"private": false}));
    github.set("/repos/acme/site", 200, &json!({"private": false}));
    live.check(now()).await;
    assert!(matches!(live.state(F), State::Open { .. }));

    let s = Setup { live, github, mcp };
    let reset = reset_in(600);
    set_low(&s, ISSUE, &an_issue(), "16", &reset);
    assert!(s.live.issue(F, 12).await.is_ok());
    assert!(
        s.live.issue(F, 13).await.is_err(),
        "16 is two factories' reserve"
    );
}

#[tokio::test]
async fn a_reset_gone_by_lifts_the_reserve() {
    let s = open().await;
    let reset = reset_in(-10);
    set_low(&s, ISSUE, &an_issue(), "0", &reset);
    assert!(s.live.issue(F, 12).await.is_ok());
    s.github.set("/repos/acme/web/issues/13", 200, &an_issue());
    assert!(s.live.issue(F, 13).await.is_ok());
}

#[tokio::test]
async fn searches_have_an_allowance_of_their_own() {
    // GitHub counts 10 searches a minute apart from the 60 calls an hour, so
    // a figure from a search says nothing of what the gate has left.
    let s = open().await;
    let reset = reset_in(60);
    set_low(&s, "/search/issues", &json!({"items": []}), "3", &reset);
    assert!(s.live.search(F, "some words").await.is_ok());
    s.github.set(ISSUE, 200, &an_issue());
    assert!(s.live.issue(F, 12).await.is_ok());
}

/// A GitHub with an allowance: `left` calls, each answer saying what remains,
/// then a real 403. The repository answers as public while any are left.
async fn counting_github(left: i64) -> (String, Arc<AtomicI64>) {
    let left = Arc::new(AtomicI64::new(left));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let shared = Arc::clone(&left);
    tokio::spawn(async move {
        loop {
            let (mut c, _) = listener.accept().await.unwrap();
            let left = Arc::clone(&shared);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let got = c.read(&mut buf).await.unwrap();
                let request = String::from_utf8_lossy(&buf[..got]).into_owned();
                let remaining = left.fetch_sub(1, Ordering::SeqCst) - 1;
                let reset = now() + 3000;
                let (status, body) = if remaining < 0 {
                    ("403 Forbidden", "{}")
                } else if request.starts_with("GET /repos/acme/web ") {
                    ("200 OK", r#"{"private":false,"visibility":"public"}"#)
                } else {
                    ("404 Not Found", "{}")
                };
                let answer = format!(
                    "HTTP/1.1 {status}\r\nx-ratelimit-remaining: {}\r\nx-ratelimit-reset: {reset}\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    remaining.max(0),
                    body.len(),
                );
                let _ = c.write_all(answer.as_bytes()).await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), left)
}

#[tokio::test]
async fn lookups_leave_the_gate_its_allowance() {
    let (url, left) = counting_github(60).await;
    let gh = Anonymous::new_at(&url);
    assert_eq!(gh.visibility("acme/web").await, Seen::Public);
    // A visitor has the model look up numbers that are kept nowhere.
    for n in 1000..1062u64 {
        let _ = gh.issue("acme/web", n).await;
    }
    assert_eq!(left.load(Ordering::SeqCst), 10, "the reserve is untouched");
    // The six rounds of the hour, and the gate never runs dry.
    for _ in 0..6 {
        assert_eq!(gh.visibility("acme/web").await, Seen::Public);
    }
}

#[tokio::test]
async fn a_lookup_costs_one_fetch_of_the_factory_a_minute() {
    let s = open().await;
    s.github.set(ISSUE, 200, &an_issue());
    let other = "/repos/acme/web/issues/13";
    s.github.set(other, 200, &an_issue());
    s.live.issue(F, 12).await.unwrap();
    s.live.issue(F, 13).await.unwrap();
    let fetches = s
        .mcp
        .seen()
        .iter()
        .filter(|c| c.body["params"]["name"] == "factory_issues")
        .count();
    assert_eq!(fetches, 1);
}

#[tokio::test]
async fn a_reset_gone_by_does_not_wait() {
    let s = open().await;
    let reset = reset_in(-10);
    s.github
        .set_raw(ISSUE, 403, "{}", &[("x-ratelimit-reset", &reset)]);
    assert!(s.live.issue(F, 12).await.is_err());
    s.github.set(ISSUE, 200, &an_issue());
    assert!(s.live.issue(F, 12).await.is_ok());
}

#[tokio::test]
async fn a_403_without_a_reset_still_waits() {
    let s = open().await;
    s.github.set_raw(ISSUE, 403, "{}", &[]);
    assert!(s.live.issue(F, 12).await.is_err());
    let seen = s.github.seen().len();
    assert!(s.live.search(F, "some words").await.is_err());
    assert_eq!(s.github.seen().len(), seen);
}

#[tokio::test]
async fn search_query_names_the_repo_once() {
    let s = open().await;
    s.github.set(
        "/search/issues",
        200,
        &json!({"items": [
            {"number": 3, "title": "Three", "state": "open", "body": "not given"},
            {"number": 4, "title": "Four", "state": "closed"},
        ]}),
    );
    let v = s.live.search(F, "repo:other/private x").await.unwrap();
    assert_eq!(
        v["results"],
        json!([
            {"number": 3, "title": "Three", "state": "open"},
            {"number": 4, "title": "Four", "state": "closed"},
        ])
    );
    assert_eq!(v["untrusted"], true);
    assert!(v["source"].is_string());
    let seen = s
        .github
        .seen()
        .into_iter()
        .find(|c| c.path == "/search/issues")
        .unwrap();
    let q = seen
        .query
        .split('&')
        .find_map(|p| p.strip_prefix("q="))
        .unwrap();
    assert_eq!(decode(q), "repo:acme/web is:issue repoother private x");
}

#[tokio::test]
async fn search_gives_at_most_five() {
    let s = open().await;
    let items: Vec<Value> = (1..=9)
        .map(|n| json!({"number": n, "title": "t", "state": "open"}))
        .collect();
    s.github
        .set("/search/issues", 200, &json!({"items": items}));
    let v = s.live.search(F, "some words").await.unwrap();
    assert_eq!(v["results"].as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn search_with_nothing_left_of_its_words_asks_nothing() {
    let s = open().await;
    assert!(s.live.search(F, "::").await.is_err());
    assert_eq!(s.github.asked("/search/issues"), 0);
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

#[tokio::test]
async fn no_authorization_header_reaches_github() {
    let s = open().await;
    let mut issue = an_issue();
    issue["comments"] = json!(1);
    s.github.set(ISSUE, 200, &issue);
    s.github.set(COMMENTS, 200, &json!([comment(1)]));
    s.github.set("/search/issues", 200, &json!({"items": []}));
    s.live.issue(F, 12).await.unwrap();
    s.live.search(F, "some words").await.unwrap();
    s.live.recheck(F, now()).await;
    let seen = s.github.seen();
    assert!(seen.len() >= 5, "{seen:?}");
    for c in seen {
        assert!(!c.headers.contains_key("authorization"), "{c:?}");
        assert!(!c.headers.contains_key("cookie"), "{c:?}");
        assert_eq!(c.headers["user-agent"], "industry-concierge");
        assert_eq!(c.headers["accept"], "application/vnd.github+json");
        assert!(
            !c.headers.values().any(|v| v == fake_mcp::KEY),
            "the factory's key went to GitHub: {c:?}"
        );
    }
}

#[tokio::test]
async fn errors_are_the_service_s_own() {
    let s = open().await;
    s.mcp.set(Script {
        status: Some(500),
        ..dashboard_script()
    });
    s.github.set_raw(ISSUE, 500, "a server's own words", &[]);
    for err in [
        s.live.overview(F).await.unwrap_err(),
        s.live.issue(F, 12).await.unwrap_err(),
    ] {
        for word in ["127.0.0.1", "500", "server's own"] {
            assert!(!err.contains(word), "{err}");
        }
    }
}
