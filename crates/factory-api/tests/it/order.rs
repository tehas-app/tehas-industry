//! The start order (tehas#1918): the arguments of `tehas order set`, and
//! `tehas order --json` and the `order` object of `tehas status --json` as
//! industry reads them. The vendored samples (`order.*.json` and the
//! `order` of `status.busy.json`) are the shapes tehas prints; the ones
//! written here add what the samples do not show, such as an order set
//! without an expiry.

use factory_api::{
    Api, ORDER_MAX, OrderSet, OrderShow, OrderState, START_ORDER, Status, issue_list, order_clear,
    order_show,
};
use serde_json::{Value, json};

const STATUS_JSON: &str = include_str!("../fixtures/status.json");
const ORDER_OK: &str = include_str!("../../../../vendor/tehas/api/order.sample.json");
const ORDER_EXPIRED: &str = include_str!("../../../../vendor/tehas/api/order.expired.json");
const ORDER_NONE: &str = include_str!("../../../../vendor/tehas/api/order.empty.json");
const ORDER_UNREADABLE: &str = include_str!("../../../../vendor/tehas/api/order.unreadable.json");
const BUSY: &str = include_str!("../../../../vendor/tehas/api/status.busy.json");

fn set(issues: &[u64], only: bool, for_seconds: Option<u32>, reason: Option<&str>) -> OrderSet {
    OrderSet {
        issues: issues.to_vec(),
        only,
        for_seconds,
        reason: reason.map(str::to_owned),
    }
}

#[test]
fn order_set_arguments() {
    assert_eq!(
        set(&[12, 8], true, None, Some("industry queue"))
            .args()
            .unwrap(),
        [
            "order",
            "set",
            "--issues",
            "12,8",
            "--only",
            "--reason",
            "industry queue"
        ]
    );
    assert_eq!(
        set(&[3], false, Some(1), None).args().unwrap(),
        ["order", "set", "--issues", "3", "--for", "1"]
    );
    assert_eq!(order_clear(), ["order", "clear", "--json"]);
    assert_eq!(order_show(), ["order", "--json"]);
}

#[test]
fn order_set_refuses_what_tehas_would() {
    // An empty list is an order: with --only nothing starts.
    assert_eq!(
        set(&[], true, None, None).args().unwrap(),
        ["order", "set", "--issues", "", "--only"]
    );
    // A repeat, issue 0, one past nine digits.
    assert_eq!(set(&[4, 5, 4], true, None, None).args(), None);
    assert_eq!(set(&[0], true, None, None).args(), None);
    assert_eq!(set(&[1_000_000_000], true, None, None).args(), None);
    // An expiry of 0, or one longer than tehas takes. None is an order
    // that lasts, as industry sends it.
    assert_eq!(set(&[4], true, Some(0), None).args(), None);
    assert_eq!(set(&[4], true, Some(1_000_000_000), None).args(), None);
    assert!(set(&[4], true, Some(999_999_999), None).args().is_some());
    assert_eq!(
        set(&[4], true, None, None).args().unwrap(),
        ["order", "set", "--issues", "4", "--only"]
    );
    // More than 200 issues.
    let many: Vec<u64> = (1..=ORDER_MAX as u64 + 1).collect();
    assert_eq!(set(&many, true, None, None).args(), None);
    assert!(set(&many[..ORDER_MAX], true, None, None).args().is_some());
    // A reason tehas would have to change.
    let long = "x".repeat(201);
    for bad in ["", "two\nlines", "tab\there", long.as_str()] {
        assert_eq!(set(&[4], true, None, Some(bad)).args(), None, "{bad:?}");
    }
    assert!(
        set(&[4], true, None, Some(&"x".repeat(200)))
            .args()
            .is_some()
    );
}

#[test]
fn issue_lists_are_read_strictly() {
    assert_eq!(issue_list("12,8"), Some(vec![12, 8]));
    assert_eq!(issue_list("7"), Some(vec![7]));
    assert_eq!(issue_list(""), Some(vec![]));
    for bad in [
        ",",
        " ",
        "1,",
        ",1",
        "1,,2",
        "1, 2",
        "01",
        "0",
        "1,1",
        "a",
        "-1",
        "1234567890",
    ] {
        assert_eq!(issue_list(bad), None, "{bad:?}");
    }
    let many: Vec<String> = (1..=ORDER_MAX + 1).map(|n| n.to_string()).collect();
    assert_eq!(issue_list(&many.join(",")), None);
    assert_eq!(
        issue_list(&many[..ORDER_MAX].join(",")).map(|l| l.len()),
        Some(ORDER_MAX)
    );
}

#[test]
fn order_show_reads_all_four_states() {
    let ok = OrderShow::parse(
        r#"{"api":1,"state":"ok","issues":[12,8],"only":true,"until":"2026-11-12T10:00:00Z","reason":"industry queue"}"#,
    )
    .unwrap();
    assert_eq!(ok.order.state, OrderState::Ok);
    assert_eq!(ok.order.issues, vec![12, 8]);
    assert_eq!(ok.order.only, Some(true));
    assert_eq!(
        ok.order.until.map(|t| t.to_rfc3339()),
        Some("2026-11-12T10:00:00+00:00".to_owned())
    );
    assert_eq!(ok.order.reason.as_deref(), Some("industry queue"));
    assert!(ok.holds(&set(&[12, 8], true, None, None)));
    assert!(!ok.holds(&set(&[8, 12], true, None, None)));
    assert!(!ok.holds(&set(&[12, 8], false, None, None)));

    // Set without --for and without a reason: both are left out.
    let lasting = OrderShow::parse(r#"{"api":1,"state":"ok","issues":[3],"only":false}"#).unwrap();
    assert_eq!(lasting.order.until, None);
    assert_eq!(lasting.order.reason, None);
    assert_eq!(lasting.order.only, Some(false));

    let expired = OrderShow::parse(
        r#"{"api":1,"state":"expired","issues":[3],"only":true,"until":"2026-11-12T10:00:00Z"}"#,
    )
    .unwrap();
    assert_eq!(expired.order.state, OrderState::Expired);
    assert!(!expired.holds(&set(&[3], true, None, None)));

    let none = OrderShow::parse(r#"{"api":1,"state":"none"}"#).unwrap();
    assert_eq!(none.order.state, OrderState::None);
    assert!(none.order.issues.is_empty());
    assert_eq!(none.order.only, None);

    let unreadable = OrderShow::parse(r#"{"api":1,"state":"unreadable"}"#).unwrap();
    assert_eq!(unreadable.order.state, OrderState::Unreadable);
}

#[test]
fn the_vendored_orders_parse() {
    let ok = OrderShow::parse(ORDER_OK).unwrap();
    assert_eq!(ok.order.state, OrderState::Ok);
    assert_eq!(ok.order.issues, vec![12, 8]);
    assert_eq!(ok.order.only, Some(true));
    assert_eq!(
        ok.order.until.map(|t| t.to_rfc3339()),
        Some("2026-10-17T15:00:20+00:00".to_owned())
    );
    assert_eq!(ok.order.reason.as_deref(), Some("held"));
    assert!(ok.holds(&set(&[12, 8], true, None, None)));

    let expired = OrderShow::parse(ORDER_EXPIRED).unwrap();
    assert_eq!(expired.order.state, OrderState::Expired);
    assert!(!expired.holds(&set(&[12, 8], true, None, None)));

    let none = OrderShow::parse(ORDER_NONE).unwrap();
    assert_eq!(none.order.state, OrderState::None);
    assert!(none.order.issues.is_empty());

    let unreadable = OrderShow::parse(ORDER_UNREADABLE).unwrap();
    assert_eq!(unreadable.order.state, OrderState::Unreadable);
    assert!(!unreadable.holds(&set(&[12, 8], true, None, None)));

    let busy = Status::parse(BUSY).unwrap().order.unwrap();
    assert_eq!(busy.state, OrderState::Ok);
    assert_eq!(busy.issues, vec![42, 40]);
    assert_eq!(busy.only, Some(true));
    assert_eq!(busy.reason.as_deref(), Some("release queue"));
}

#[test]
fn order_show_refuses_what_this_version_never_answers() {
    for bad in [
        // Another API version, or none.
        r#"{"api":2,"state":"none"}"#,
        r#"{"state":"none"}"#,
        // An order it holds, without `only`.
        r#"{"api":1,"state":"ok","issues":[3]}"#,
        r#"{"api":1,"state":"expired","issues":[3]}"#,
        // Issues that are not numbers.
        r#"{"api":1,"state":"ok","issues":["3"],"only":true}"#,
    ] {
        assert!(OrderShow::parse(bad).is_err(), "{bad}");
    }
}

fn status_with(order: Option<Value>) -> Status {
    let mut v: Value = serde_json::from_str(STATUS_JSON).unwrap();
    if let Some(o) = order {
        v["order"] = o;
    }
    Status::parse(&v.to_string()).unwrap()
}

#[test]
fn status_reads_its_order_object() {
    let s = status_with(Some(json!({
        "state": "ok", "issues": [12, 8], "only": true,
        "until": "2026-11-12T10:00:00Z", "reason": "industry queue",
    })));
    let o = s.order.unwrap();
    assert_eq!(o.state, OrderState::Ok);
    assert_eq!(o.issues, vec![12, 8]);
    // An older tehas says nothing of an order.
    assert_eq!(status_with(None).order, None);
    // One that does not read costs the status nothing.
    assert_eq!(status_with(Some(json!({"state": 3}))).order, None);
    assert_eq!(status_with(Some(json!("ok"))).order, None);
    // A state industry does not know reads as unknown.
    let odd = status_with(Some(json!({"state": "odd"}))).order.unwrap();
    assert_eq!(odd.state, OrderState::Unknown);
}

#[test]
fn start_order_is_a_needed_feature() {
    assert!(factory_api::NEEDED.contains(&START_ORDER));
    assert!(!factory_api::OPTIONAL.contains(&START_ORDER));
    let api = Api::parse(
        r#"{"api":1,"repo":"acme/web","features":["status","limit","start-order","host-message","host-message-health","refresh-pr","refresh-pr-starts"]}"#,
    )
    .unwrap();
    assert!(api.has(START_ORDER));
    assert!(api.check_manageable().is_ok());
    // A tehas before v0.29.0 has no `tehas order`: industry does not manage it.
    let old = Api::parse(r#"{"api":1,"repo":"acme/web","features":["status","limit"]}"#).unwrap();
    assert!(matches!(
        old.check_manageable(),
        Err(factory_api::Error::Missing(START_ORDER))
    ));
}
