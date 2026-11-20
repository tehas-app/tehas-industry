//! Within version 1 tehas may add a value to a word it gives. Each reader
//! here reads a value it has not seen as unknown, not as an error, and what
//! it then does with it is the careful thing. One test per enum, each on a
//! vendored sample with the word changed.

use factory_api::disk::Disk;
use factory_api::settings_rules::{Rules, When};
use factory_api::{
    CycleKind, Cycles, DiskCycles, Drain, History, HostMessageLevel, HostMessageSet, HostMessages,
    LimitShow, LimitState, OrderSet, OrderShow, OrderState, RefreshAsk, StartAsk, mcp,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const LIMIT: &str = include_str!("../../../../vendor/tehas/api/limit.sample.json");
const DRAIN: &str = include_str!("../../../../vendor/tehas/api/drain.sample.json");
const ORDER: &str = include_str!("../../../../vendor/tehas/api/order.sample.json");
const HISTORY: &str = include_str!("../../../../vendor/tehas/api/history.sample.json");
const MESSAGES: &str = include_str!("../../../../vendor/tehas/api/host-messages.sample.json");
const RULES: &str = include_str!("../../../../vendor/tehas/api/settings-rules.json");
const CYCLES: &str = include_str!("../../../../vendor/tehas/api/disk-cycles.sample.json");
const DISK_FULL: &str = include_str!("../../../../vendor/tehas/api/disk.full.json");

/// `text` with `change` made to it.
fn changed(text: &str, change: impl FnOnce(&mut Value)) -> String {
    let mut v: Value = serde_json::from_str(text).unwrap();
    change(&mut v);
    v.to_string()
}

#[test]
fn an_unseen_limit_state_is_unknown_and_never_lasts() {
    let l = LimitShow::parse(&changed(LIMIT, |v| v["state"] = json!("paused"))).unwrap();
    assert_eq!(l.limit.state, LimitState::Unknown);
    // Not a limit industry may read as one that lasts, nor one it set.
    assert!(!l.limit.lasts());
    let d = Drain::parse(&changed(DRAIN, |v| v["limit"]["state"] = json!("paused"))).unwrap();
    assert_eq!(d.limit.state, LimitState::Unknown);
}

#[test]
fn an_unseen_order_state_is_unknown_and_confirms_nothing() {
    let o = OrderShow::parse(&changed(ORDER, |v| v["state"] = json!("paused"))).unwrap();
    assert_eq!(o.order.state, OrderState::Unknown);
    let asked = OrderSet {
        issues: o.order.issues.clone(),
        only: true,
        for_seconds: None,
        reason: None,
    };
    assert!(!o.holds(&asked));
}

#[test]
fn an_unseen_history_kind_is_unknown_and_the_line_kept() {
    let text = changed(HISTORY, |v| v["runs"][0]["kind"] = json!("refresh"));
    let h = History::parse(&text).unwrap();
    let whole = History::parse(HISTORY).unwrap();
    assert_eq!(h.cycles.len(), whole.cycles.len());
    assert_eq!(h.cycles[0].kind, CycleKind::Unknown);
    assert_eq!(h.cycles[0].issue, whole.cycles[0].issue);
}

#[test]
fn an_unseen_message_level_is_unknown_and_never_sent() {
    let text = changed(MESSAGES, |v| v["messages"][0]["level"] = json!("loud"));
    let m = HostMessages::parse(&text).unwrap();
    assert_eq!(m.messages[0].level, HostMessageLevel::Unknown);
    assert_eq!(HostMessageLevel::Unknown.word(), None);
    let set = HostMessageSet {
        id: "a".to_owned(),
        level: HostMessageLevel::Unknown,
        text: "x".to_owned(),
        link: None,
    };
    assert_eq!(set.args(), None);
    // What a list shows at a level industry does not know is never taken for
    // what industry would set.
    let warn = HostMessageSet {
        level: HostMessageLevel::Warn,
        ..set
    };
    let mut shown = m.messages[0].clone();
    shown.id = warn.id.clone();
    shown.text = warn.text.clone();
    shown.link = None;
    assert!(!warn.shown_by(&shown));
}

#[test]
fn an_unseen_when_is_unknown_and_its_setting_always_checked() {
    let text = changed(RULES, |v| v["settings"][0]["when"] = json!("sometimes"));
    let r = Rules::parse(&text).unwrap();
    let row = &r.settings[0];
    assert_eq!(row.when, When::Unknown);
    // Even empty, the console is asked: industry does not decide a rule it
    // does not know.
    let values = BTreeMap::from([(row.name.clone(), String::new())]);
    assert_eq!(r.to_check(&values), [(row.name.as_str(), "")]);
}

#[test]
fn an_unseen_cycles_state_is_unknown_and_says_nothing_of_who_writes() {
    let text = changed(CYCLES, |v| v["cycles"]["state"] = json!("partial"));
    let d = DiskCycles::parse(&text).unwrap();
    assert_eq!(
        d.cycles,
        Cycles::Unknown {
            state: "partial".to_owned()
        }
    );
}

#[test]
fn an_unseen_cut_or_docker_state_reads_as_not_whole() {
    let text = changed(DISK_FULL, |v| {
        v["full"]["places"][3]["cut"] = json!("soon");
        v["full"]["docker"]["state"] = json!("maybe");
    });
    let d = Disk::parse(&text).unwrap();
    let lines = d.lines();
    assert!(
        lines.contains(&"cut place <home>/tehas/deep: soon".to_owned()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"cut docker system df".to_owned()),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|l| l.starts_with("docker ")), "{lines:?}");
}

#[test]
fn an_unseen_mcp_limit_state_stops_every_start() {
    for (state, stops) in [("paused", true), ("ok", false), ("lasts", false)] {
        let s = mcp::Status::read(&json!({"limit": {"state": state}})).unwrap();
        assert_eq!(s.limit.stops(), stops, "{state}");
    }
}

#[test]
fn an_unseen_exit_is_broken() {
    assert_eq!(StartAsk::from_exit(5, "x"), StartAsk::Broken(5));
    assert_eq!(RefreshAsk::from_exit(5, "x"), RefreshAsk::Broken(5));
}
