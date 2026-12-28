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

/// What `tehas plugin --json` prints with an adapter row: the row as the
/// plugin of kind `adapter` in `plugins`, as the vendored kit prints
/// it (#2506). `None` prints no such plugin: the factory reports no row.
fn plugin_answer(adapter: Option<Value>) -> Output {
    let mut v = json!({
        "api": 1,
        "adapter": "github",
        "plugins": [],
    });
    if let Some(r) = adapter {
        v["plugins"] = json!([r]);
    }
    ok(&v)
}

/// An adapter row as the kit prints it, every field of tehas's schema.
fn row_json() -> Value {
    json!({
        "name": "github",
        "kind": "adapter",
        "url": null,
        "tag": "v0.9.0",
        "commit": COMMIT,
        "asset_sha256": ASSET,
        "component_sha256": COMPONENT,
        "grants": [],
        "state": "ready",
        "refusal": null,
        "manifest_sha256": null,
        "package_sha256": null,
        "vetted_serial": null,
        "standing": "none",
        "standing_why": null,
        "last_run": null,
        "tokens_today": 0,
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
    assert_eq!(
        why,
        "tehas plugin: exit 78: it said \"TEHAS_PLUGINS names no plugin\""
    );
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

/// The reason the row keeps of `out`, as `tehas plugin --json` answered
/// it for factory a, and the text status of that turn.
async fn kept_reason(out: Output) -> (String, String) {
    let (fake, s, mut m) = one();
    fake.adapter("a", out);
    tick(&fake, &s, None, &UsageDb, &mut m, T).await;
    let snap = industry_loop::status::snapshot(&s, &m, T);
    let a = snap.pools[0].factories[0].adapter.clone();
    assert_eq!(a.read, AdapterRead::Unreadable, "{a:?}");
    let view = industry_loop::status::View::new(snap, vec![]);
    let text = industry_loop::status::render(&view, view.at, None);
    (a.why.expect("the read says why"), text)
}

/// The most of a reason the row keeps, in characters: the cap industry
/// puts on the other factory reasons it prints.
const WHY_MAX: usize = 200;

/// A reason is one line a person reads, whatever the factory printed.
fn one_clean_line(why: &str) {
    assert!(why.chars().count() <= WHY_MAX, "{} characters", why.len());
    assert!(
        !why.chars()
            .any(|c| c.is_control()
                || matches!(c, '\u{2028}' | '\u{2029}' | '\u{200e}' | '\u{202e}')),
        "{why:?}"
    );
}

/// A row with `change` made to it, as the factory answers it.
fn changed_row(change: impl FnOnce(&mut Value)) -> Output {
    let mut r = row_json();
    change(&mut r);
    plugin_answer(Some(r))
}

#[tokio::test]
async fn a_reason_of_a_megabyte_is_cut() {
    let big = "g".repeat(1_000_000);
    let (why, text) = kept_reason(changed_row(|r| r["commit"] = big.into())).await;
    one_clean_line(&why);
    assert!(why.starts_with("tehas plugin: "), "{why}");
    assert!(
        why.ends_with("\u{2026}\""),
        "a cut reason says it was cut: {why}"
    );
    let longest = text.lines().map(str::len).max().unwrap_or(0);
    assert!(longest < 1024, "a line of {longest} bytes");
}

#[tokio::test]
async fn a_reason_cannot_forge_a_status_line() {
    let forged = "x\n  fake line: everything fine";
    let (why, text) = kept_reason(changed_row(|r| r["state"] = forged.into())).await;
    one_clean_line(&why);
    assert!(
        why.contains("x\\n  fake line"),
        "the newline is shown: {why}"
    );
    assert!(
        !text
            .lines()
            .any(|l| l.trim_start().starts_with("fake line")),
        "a forged line: {text}"
    );
}

#[tokio::test]
async fn a_reason_carries_no_escape_sequence() {
    let (why, text) = kept_reason(changed_row(|r| {
        r["state"] = "x\u{1b}[2J\r\u{7f}\u{9b}31m".into()
    }))
    .await;
    one_clean_line(&why);
    assert!(!text.contains('\u{1b}'), "{text:?}");
    assert!(!text.contains('\r'), "{text:?}");
    assert!(why.contains("\\u{1b}[2J"), "the escape is shown: {why}");
}

/// A field industry does not know is passed over, and nothing of its name
/// is shown (#3360).
#[tokio::test]
async fn a_field_nobody_knows_is_passed_over_and_not_shown() {
    let (fake, s, mut m) = one();
    fake.adapter(
        "a",
        changed_row(|r| {
            r["external"] = json!(true);
            r["\n\u{1b}[31mspoof\u{202e}"] = json!(true);
        }),
    );
    tick(&fake, &s, None, &UsageDb, &mut m, T).await;
    let snap = industry_loop::status::snapshot(&s, &m, T);
    let a = &snap.pools[0].factories[0].adapter;
    assert_eq!((a.read, &a.why), (AdapterRead::Row, &None));
    let view = industry_loop::status::View::new(snap, vec![]);
    let text = industry_loop::status::render(&view, view.at, None);
    assert!(!text.contains("spoof"), "{text:?}");
}

#[tokio::test]
async fn a_word_with_control_bytes_is_shown_not_kept() {
    let spoof = "\n\u{1b}[31mspoof\u{202e}";
    let (why, _) = kept_reason(changed_row(|r| r["state"] = spoof.into())).await;
    one_clean_line(&why);
    assert!(why.contains("unknown variant"), "{why}");
    assert!(why.contains("spoof"), "{why}");
}

/// A refused exit whose message holds an escape and runs long is kept the
/// same way: every reason that reaches the row passes the one cleaner.
#[tokio::test]
async fn a_refused_exit_s_reason_is_cleaned_too() {
    let msg = format!("\u{1b}[31mred{}", "r".repeat(500));
    let (why, _) = kept_reason(super::r#loop::failed(78, &msg)).await;
    one_clean_line(&why);
    assert!(
        why.starts_with("tehas plugin: exit 78: it said \"\\u{1b}[31mred"),
        "{why}"
    );
}

/// A row whose tag industry cannot use, too long or not one line, is kept
/// as not read with the reason, as the api tag is kept out: the tag never
/// reaches the row.
#[tokio::test]
async fn a_row_whose_tag_industry_cannot_use_does_not_read() {
    for tag in ["v1\nfake".to_owned(), "v".repeat(65)] {
        let (why, text) = kept_reason(changed_row(|r| r["tag"] = tag.clone().into())).await;
        assert_eq!(
            why,
            "tehas plugin: the adapter reports a tag industry cannot use"
        );
        assert!(!text.contains(&tag), "{text}");
    }
}

/// A tag that holds a character a line hides (a line or paragraph
/// separator, a bidi override, a zero width space, a byte order mark) is
/// not kept either: the row does not read, and the character reaches
/// neither `status.json` nor the `industry status` line.
#[tokio::test]
async fn a_tag_with_a_hidden_character_does_not_read() {
    for tag in [
        "v1\u{2028}  b  adapter v9 at deadbeefdead, ready",
        "v1\u{202e}0.9.0",
        "v0.9.0\u{200b}",
        "\u{feff}v0.9.0",
    ] {
        let (fake, s, mut m) = one();
        fake.adapter("a", changed_row(|r| r["tag"] = tag.into()));
        tick(&fake, &s, None, &UsageDb, &mut m, T).await;
        let snap = industry_loop::status::snapshot(&s, &m, T);
        let a = snap.pools[0].factories[0].adapter.clone();
        assert_eq!(a.read, AdapterRead::Unreadable, "{tag:?}: {a:?}");
        assert_eq!(a.tag, None, "{tag:?}");
        let json = serde_json::to_string(&snap).unwrap();
        let view = industry_loop::status::View::new(snap, vec![]);
        let text = industry_loop::status::render(&view, view.at, None);
        for (what, out) in [("status.json", &json), ("industry status", &text)] {
            assert!(
                !out.chars()
                    .any(|c| c != '\n' && wire::view_list::hides_char(c)),
                "{tag:?} reached {what}: {out:?}"
            );
        }
    }
}

/// A tag of whitespace alone names nothing, as an empty tag does: the row
/// does not read.
#[tokio::test]
async fn a_tag_of_whitespace_does_not_read() {
    for tag in [" ", "   "] {
        let (fake, s, mut m) = one();
        fake.adapter("a", changed_row(|r| r["tag"] = tag.into()));
        tick(&fake, &s, None, &UsageDb, &mut m, T).await;
        let snap = industry_loop::status::snapshot(&s, &m, T);
        let a = &snap.pools[0].factories[0].adapter;
        assert_eq!(a.read, AdapterRead::Unreadable, "{tag:?}: {a:?}");
        assert_eq!(a.tag, None, "{tag:?}");
    }
}

/// A field the read does not know is passed over, its name and its value: the
/// row stands as it would without it, and what the loop keeps and prints of the
/// factory holds nothing of either.
#[tokio::test]
async fn nothing_of_a_field_the_read_does_not_know_is_kept_or_printed() {
    let seen = async |out: Output| {
        let (fake, s, mut m) = one();
        fake.adapter("a", out);
        tick(&fake, &s, None, &UsageDb, &mut m, T).await;
        let snap = industry_loop::status::snapshot(&s, &m, T);
        assert_eq!(snap.pools[0].factories[0].adapter.read, AdapterRead::Row);
        let kept = serde_json::to_string(&snap).unwrap();
        let view = industry_loop::status::View::new(snap, vec![]);
        let text = industry_loop::status::render(&view, view.at, None);
        (kept, text)
    };
    let hostile = "x\n  fake line: \u{1b}[31mspoof\u{202e}";
    let with = seen(changed_row(|r| {
        r[hostile] = json!({"why": hostile, "list": [hostile]});
    }))
    .await;
    let without = seen(changed_row(|_| {})).await;
    assert_eq!(with, without);
    for out in [&with.0, &with.1] {
        assert!(
            !out.contains("spoof") && !out.contains("fake line"),
            "{out}"
        );
    }
}

/// A cut at the cap never lands inside an escape: the line holds whole
/// shown characters, then the ellipsis.
#[tokio::test]
async fn a_cut_reason_ends_on_a_whole_escape() {
    let state = format!("{}{}", "g".repeat(100), "\u{1b}".repeat(50));
    let (why, _) = kept_reason(changed_row(|r| r["state"] = state.into())).await;
    one_clean_line(&why);
    let kept = why.strip_suffix("\u{2026}\"").expect("the reason is cut");
    assert!(kept.ends_with("\\u{1b}"), "{why}");
}

/// A factory that leaves the settings leaves no adapter row behind, as it
/// leaves nothing else the loop keeps of it.
#[tokio::test]
async fn a_factory_that_is_gone_keeps_no_adapter_row() {
    let fake = Fake::default().with("a", machine()).with("b", machine());
    fake.adapter("b", plugin_answer(Some(row_json())));
    let both = settings(2, &[("a", Priority::Normal), ("b", Priority::Normal)]);
    let mut m = Memory::default();
    tick(&fake, &both, None, &UsageDb, &mut m, T).await;
    assert!(m.adapter.contains_key("b"), "b's row was kept");
    let only_a = settings(2, &[("a", Priority::Normal)]);
    tick(&fake, &only_a, None, &UsageDb, &mut m, T + 30).await;
    assert!(
        !m.adapter.contains_key("b"),
        "the row of a factory that is gone was kept"
    );
    assert!(m.adapter.contains_key("a"));
}
