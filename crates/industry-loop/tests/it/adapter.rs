//! The loop's read of each factory's adapter row (#2506): the loop asks
//! `tehas plugin --json` beside the api question, keeps what the factory
//! said in the snapshot, and asks nothing and changes nothing while it
//! does. A factory that refuses the read is the true answer today, not a
//! fault of the loop.

use decision::Priority;
use factory_api::factory::Output;
use industry_loop::UsageDb;
use industry_loop::status::{AdapterRead, AdapterRow, AdapterState};
use industry_loop::tick::{Memory, tick};
use serde_json::{Value, json};
use std::time::Duration;

use super::r#loop::{Fake, T, machine, ok, settings};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const ASSET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const COMPONENT: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

/// What `tehas plugin --json` prints with an adapter row: the row beside
/// `api` and `plugins`, as the factory change of #2506 will print it.
fn plugin_answer(adapter: Option<Value>) -> Output {
    let mut v = json!({
        "api": 1,
        "plugins": [],
    });
    if let Some(a) = adapter {
        v["adapter"] = a;
    }
    ok(&v)
}

fn row_json() -> Value {
    json!({
        "kind": "adapter",
        "tag": "v0.9.0",
        "commit": COMMIT,
        "asset_sha256": ASSET,
        "component_sha256": COMPONENT,
        "state": "ready",
    })
}

fn one() -> (Fake, settings::Settings, Memory) {
    let fake = Fake::default().with("a", machine());
    let s = settings(1, &[("a", Priority::Normal)]);
    (fake, s, Memory::default())
}

#[tokio::test]
async fn the_snapshot_names_each_factory_s_adapter_row() {
    let (fake, s, mut m) = one();
    fake.adapter("a", plugin_answer(Some(row_json())));
    tick(&fake, &s, None, &UsageDb, &mut m, T).await;
    let snap = industry_loop::status::snapshot(&s, &m, T);
    let f = &snap.pools[0].factories[0];
    assert_eq!(f.adapter.read, AdapterRead::Row);
    assert_eq!(f.adapter.tag.as_deref(), Some("v0.9.0"));
    assert_eq!(f.adapter.commit.as_deref(), Some(COMMIT));
    assert_eq!(f.adapter.asset_sha256.as_deref(), Some(ASSET));
    assert_eq!(f.adapter.component_sha256.as_deref(), Some(COMPONENT));
    assert_eq!(f.adapter.state, Some(AdapterState::Ready));
    assert_eq!(f.adapter.why, None);
}

#[tokio::test]
async fn a_factory_that_reports_no_adapter_row_says_none() {
    let (fake, s, mut m) = one();
    fake.adapter("a", plugin_answer(None));
    tick(&fake, &s, None, &UsageDb, &mut m, T).await;
    let snap = industry_loop::status::snapshot(&s, &m, T);
    assert_eq!(
        snap.pools[0].factories[0].adapter,
        AdapterRow::no_row(),
        "the factory said it has no row"
    );
}

/// The true answer until the factory release that ships the row: every
/// released factory exits 78 under the plugins hold. The row reads not
/// read, with the reason, and the factory is managed and decided all the
/// same: the read's failure is no fault of the loop, and is no problem.
#[tokio::test]
async fn a_plugin_read_that_fails_is_said_and_costs_the_loop_nothing() {
    let (fake, s, mut m) = one();
    // The Fake refuses an adapter it was not given: exit 78, plugins held.
    let log = tick(&fake, &s, None, &UsageDb, &mut m, T).await;
    let snap = industry_loop::status::snapshot(&s, &m, T);
    let f = &snap.pools[0].factories[0];
    assert_eq!(f.adapter.read, AdapterRead::Unreadable);
    let why = f.adapter.why.clone().expect("the read says why");
    // The reason says which command failed and which exit it was, and
    // names the command once.
    assert_eq!(why, "tehas plugin: exit 78: TEHAS_PLUGINS names no plugin");
    assert!(
        !log.iter().any(|l| l.contains("adapter")),
        "the refused read was said as a problem: {log:?}"
    );
    assert_eq!(m.managed.get("a"), Some(&true), "the factory is managed");
    assert!(f.problem.is_none(), "{:?}", f.problem);
    // An answer that does not read says that too, with its reason.
    let (fake, s, mut m) = one();
    fake.adapter("a", ok(&json!({"api": 2, "plugins": [], "adapter": {}})));
    tick(&fake, &s, None, &UsageDb, &mut m, T).await;
    let snap = industry_loop::status::snapshot(&s, &m, T);
    let f = &snap.pools[0].factories[0];
    assert_eq!(f.adapter.read, AdapterRead::Unreadable);
    let why = f.adapter.why.as_deref().expect("the read says why");
    let rest = why
        .strip_prefix("tehas plugin: ")
        .unwrap_or_else(|| panic!("{why}"));
    assert!(
        !rest.starts_with("tehas "),
        "the command is named twice: {why}"
    );
}

/// The read changes nothing on the factory: the only plugin words the
/// loop ever runs are the read's own, and it runs them once per api
/// question and nothing else.
#[tokio::test]
async fn the_adapter_read_changes_nothing() {
    let (fake, s, mut m) = one();
    fake.adapter("a", plugin_answer(Some(row_json())));
    tick(&fake, &s, None, &UsageDb, &mut m, T).await;
    let calls = fake.take();
    let plugin: Vec<&String> = calls
        .iter()
        .filter(|c| {
            c.split(':')
                .nth(1)
                .is_some_and(|a| a.trim().starts_with("plugin"))
        })
        .collect();
    assert_eq!(
        plugin,
        ["a: plugin --json"],
        "the read is one command, and one only"
    );
    // Never a write of the plugins' or the adapter's own.
    for c in &calls {
        let args = c.split(':').nth(1).unwrap().trim().to_owned();
        assert!(
            !(args.starts_with("plugin") && args != "plugin --json"),
            "the loop asked more of tehas plugin than the read: {c}"
        );
    }
}

/// A factory the loop has never asked reads as not asked, and the row is
/// kept between turns like the report of what the factory runs: the api
/// question is every API_EVERY, and so is this one.
#[tokio::test]
async fn the_row_last_between_the_questions() {
    let fake = Fake::default().with("a", machine());
    fake.adapter("a", plugin_answer(Some(row_json())));
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    tick(&fake, &s, None, &UsageDb, &mut m, T).await;
    let asks = fake.take();
    assert!(
        asks.iter().any(|c| c.ends_with("plugin --json")),
        "the first turn asks the row: {asks:?}"
    );
    // The next turn, well before API_EVERY: the row is kept and nothing
    // of it is asked again.
    tick(&fake, &s, None, &UsageDb, &mut m, T + 60).await;
    let asks = fake.take();
    assert!(
        !asks.iter().any(|c| c.ends_with("plugin --json")),
        "the row was asked again inside the cadence: {asks:?}"
    );
    let snap = industry_loop::status::snapshot(&s, &m, T + 60);
    assert_eq!(snap.pools[0].factories[0].adapter.read, AdapterRead::Row);
}

/// The seconds the backend lets one run take before it ends it: the
/// Incus backend's `RUN_TIMEOUT`.
const RUN_TIMEOUT: u64 = 20;

/// A factory whose tehas hangs on every read holds the turn for one run
/// timeout, as it did before the plugin read: the plugin read runs beside
/// the api read, never after it, so the other factories' limits are not
/// sent a timeout later.
#[tokio::test(start_paused = true)]
async fn a_factory_whose_reads_hang_holds_the_turn_for_one_timeout() {
    let fake = Fake::default().with("a", machine()).with("hung", machine());
    fake.hang("hung", RUN_TIMEOUT);
    let s = settings(2, &[("a", Priority::Normal), ("hung", Priority::Normal)]);
    let mut m = Memory::default();
    let start = tokio::time::Instant::now();
    tick(&fake, &s, None, &UsageDb, &mut m, T).await;
    let took = start.elapsed();
    let one = Duration::from_secs(RUN_TIMEOUT);
    assert!(took <= one, "the turn took {took:?}, more than one timeout");
    let landed = fake.landed_at("a").expect("a was sent its limit");
    assert!(
        landed - start <= one,
        "a's limit landed after {:?}",
        landed - start
    );
    // Both reads of the hung factory were asked, and both ended.
    let snap = industry_loop::status::snapshot(&s, &m, T);
    let hung = snap.pools[0]
        .factories
        .iter()
        .find(|f| f.name == "hung")
        .unwrap();
    assert_eq!(hung.adapter.read, AdapterRead::Unreadable);
}
