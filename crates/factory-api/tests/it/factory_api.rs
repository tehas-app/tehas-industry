//! The factory API's JSON, parsed from the examples in tehas's
//! `docs/specs/2026-10-17-factories.md` (copied verbatim into `fixtures/`).
//! The other cases change one field of those examples, as agreed with the
//! session building tehas #299 to #301.

use factory_api::{
    Api, CYCLE_WRITES, CycleWrites, Cycles, DiskCycles, Drain, Error, FREEZE, Freeze, History,
    LimitSet, LimitShow, LimitState, Status, freeze_args, history_after, history_issue, thaw_args,
};
use serde_json::{Value, json};

const API_JSON: &str = include_str!("../fixtures/api.json");
const STATUS_JSON: &str = include_str!("../fixtures/status.json");

/// The fixture with `change` applied, as JSON text.
fn changed(fixture: &str, change: impl FnOnce(&mut Value)) -> String {
    let mut v: Value = serde_json::from_str(fixture).unwrap();
    change(&mut v);
    v.to_string()
}

fn status_with(change: impl FnOnce(&mut Value)) -> Result<Status, Error> {
    Status::parse(&changed(STATUS_JSON, change))
}

fn unix(rfc3339: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .unwrap()
        .timestamp()
}

// --- tehas api --json -------------------------------------------------------

#[test]
fn api_parses_the_spec_example() {
    let api = Api::parse(API_JSON).unwrap();
    assert_eq!(api.tehas.as_deref(), Some("v0.8.0"));
    assert_eq!(api.commit.as_deref(), Some("cb6912a"));
    assert_eq!(api.repo, "janit/tehas");
    assert_eq!(api.millwright.as_deref(), Some("tehas-millwright"));
    assert!(api.has("millwright-grant"));
    api.check_manageable().unwrap();
}

#[test]
fn api_millwright_null_or_left_out_is_none() {
    let null = Api::parse(&changed(API_JSON, |v| {
        v["millwright"] = Value::Null;
        v["fixer"] = Value::Null;
    }))
    .unwrap();
    assert_eq!(null.millwright, None);
    let out = Api::parse(&changed(API_JSON, |v| {
        let o = v.as_object_mut().unwrap();
        o.remove("millwright");
        o.remove("fixer");
    }))
    .unwrap();
    assert_eq!(out.millwright, None);
}

#[test]
fn api_from_before_the_rename_gives_the_fixer_as_millwright() {
    let api = Api::parse(&changed(API_JSON, |v| {
        v.as_object_mut().unwrap().remove("millwright");
        v["fixer"] = json!("old-login");
    }))
    .unwrap();
    assert_eq!(api.millwright.as_deref(), Some("old-login"));
}

#[test]
fn an_install_with_no_tag_or_commit_is_still_managed() {
    // api.md: tehas is null from a checkout with no tag, commit null when
    // not from a git checkout.
    for field in ["tehas", "commit"] {
        let null = Api::parse(&changed(API_JSON, |v| v[field] = Value::Null)).unwrap();
        null.check_manageable().unwrap();
        let out = Api::parse(&changed(API_JSON, |v| {
            v.as_object_mut().unwrap().remove(field);
        }))
        .unwrap();
        out.check_manageable().unwrap();
    }
    let api = Api::parse(&changed(API_JSON, |v| v["tehas"] = Value::Null)).unwrap();
    assert_eq!(api.tehas, None);
}

#[test]
fn a_factory_without_limit_or_status_is_not_managed() {
    for feature in ["limit", "status"] {
        let api = Api::parse(&changed(API_JSON, |v| {
            v["features"]
                .as_array_mut()
                .unwrap()
                .retain(|f| f != feature);
        }))
        .unwrap();
        match api.check_manageable() {
            Err(Error::Missing(f)) => assert_eq!(f, feature),
            other => panic!("{feature}: {other:?}"),
        }
    }
}

#[test]
fn unknown_fields_are_ignored() {
    let api = Api::parse(&changed(API_JSON, |v| v["later"] = json!({"x": 1}))).unwrap();
    assert_eq!(api.repo, "janit/tehas");
    status_with(|v| v["later"] = json!([1])).unwrap();
}

// --- "api": 1 is checked ------------------------------------------------------

#[test]
fn every_object_must_say_api_1() {
    for bad in [json!(2), json!(0), json!("1"), Value::Null] {
        assert!(
            Api::parse(&changed(API_JSON, |v| v["api"] = bad.clone())).is_err(),
            "api {bad}"
        );
        assert!(
            status_with(|v| v["api"] = bad.clone()).is_err(),
            "status {bad}"
        );
        assert!(
            LimitShow::parse(&json!({"api": bad, "state": "none"}).to_string()).is_err(),
            "limit {bad}"
        );
    }
    let missing = changed(API_JSON, |v| {
        v.as_object_mut().unwrap().remove("api");
    });
    assert!(Api::parse(&missing).is_err());
    assert!(
        status_with(|v| {
            v.as_object_mut().unwrap().remove("api");
        })
        .is_err()
    );
}

#[test]
fn the_wrong_version_says_so() {
    let e = Api::parse(&changed(API_JSON, |v| v["api"] = json!(2))).unwrap_err();
    assert!(e.to_string().contains("version 2"), "{e}");
}

#[test]
fn not_one_json_object_is_refused() {
    for text in ["", "not json", "[]", "{}", &format!("{API_JSON}\nextra")] {
        assert!(Api::parse(text).is_err(), "{text:?}");
    }
}

// --- tehas status --json ------------------------------------------------------

#[test]
fn status_parses_the_spec_example() {
    let s = Status::parse(STATUS_JSON).unwrap();
    assert_eq!(s.time.timestamp(), unix("2026-10-17T13:59:40Z"));
    assert_eq!(s.age, 40);
    assert!(!s.stale);
    assert_eq!(s.state, "pass");
    assert!(s.reasons.is_empty());
    assert!(!s.is_paused());
    assert_eq!(s.all_hands, Some(false));
    assert_eq!(s.limit.state, LimitState::Ok);
    assert_eq!(s.limit.cycles, Some(1));
    assert_eq!(s.limit.plan, Some(true));
    assert_eq!(
        s.limit.until.map(|t| t.timestamp()),
        Some(unix("2026-10-17T14:05:00Z"))
    );
    assert_eq!(s.running.len(), 1);
    assert_eq!(s.running[0].issue, 12);
    assert_eq!(s.running[0].step.as_deref(), Some("review"));
    assert_eq!(
        s.last_start().map(|t| t.timestamp()),
        Some(unix("2026-10-17T11:20:00Z"))
    );
    let demand = s.demand.unwrap();
    assert_eq!(demand.waiting, 2);
    assert_eq!(demand.oldest_wait, Some(5400));
    let hold = s.hold.unwrap();
    assert_eq!(hold.why, "limit");
    let room = s.room.unwrap();
    assert_eq!(
        (room.cycles, room.max_awaiting, room.slice),
        (Some(3), Some(4), Some(2))
    );
    assert_eq!(room.least(), Some(2));
}

#[test]
fn either_pause_pauses() {
    assert!(
        status_with(|v| v["paused"]["local"] = json!(true))
            .unwrap()
            .is_paused()
    );
    assert!(
        status_with(|v| v["paused"]["label"] = json!(true))
            .unwrap()
            .is_paused()
    );
}

#[test]
fn stale_and_all_hands_are_read() {
    let s = status_with(|v| {
        v["stale"] = json!(true);
        v["allHands"] = json!(true);
    })
    .unwrap();
    assert!(s.stale);
    assert_eq!(s.all_hands, Some(true));
}

#[test]
fn all_hands_left_out_or_null_is_unknown() {
    let out = status_with(|v| {
        v.as_object_mut().unwrap().remove("allHands");
    })
    .unwrap();
    assert_eq!(out.all_hands, None);
    assert_eq!(
        status_with(|v| v["allHands"] = Value::Null)
            .unwrap()
            .all_hands,
        None
    );
    assert!(status_with(|v| v["allHands"] = json!("yes")).is_err());
}

#[test]
fn the_all_hands_feature() {
    let api = Api::parse(&changed(API_JSON, |v| {
        v["features"] = json!(["status", "all-hands"])
    }))
    .unwrap();
    assert!(api.has("all-hands"));
}

#[test]
fn each_limit_state() {
    let none = status_with(|v| v["limit"] = json!({"state": "none"})).unwrap();
    assert_eq!(none.limit.state, LimitState::None);
    assert_eq!(none.limit.cycles, None);

    let expired = status_with(|v| v["limit"]["state"] = json!("expired")).unwrap();
    assert_eq!(expired.limit.state, LimitState::Expired);
    assert_eq!(expired.limit.cycles, Some(1));

    let unreadable = status_with(|v| v["limit"] = json!({"state": "unreadable"})).unwrap();
    assert_eq!(unreadable.limit.state, LimitState::Unreadable);

    let nulls = status_with(|v| {
        v["limit"] = json!({"state": "none", "cycles": null, "plan": null, "until": null})
    })
    .unwrap();
    assert_eq!(nulls.limit, none.limit);
}

#[test]
fn an_unknown_limit_state_reads_as_unknown() {
    let s = status_with(|v| v["limit"]["state"] = json!("later")).unwrap();
    assert_eq!(s.limit.state, LimitState::Unknown);
    assert!(!s.limit.lasts());
    // A state is a word: anything else still does not read.
    assert!(status_with(|v| v["limit"]["state"] = json!(3)).is_err());
}

#[test]
fn fields_left_out_when_unknown() {
    let s = status_with(|v| {
        v["running"][0].as_object_mut().unwrap().remove("step");
        v["demand"] = json!({"waiting": 0});
        v["hold"] = Value::Null;
        v["room"] = json!({"cycles": 3});
    })
    .unwrap();
    assert_eq!(s.running[0].step, None);
    assert_eq!(s.demand.unwrap().oldest_wait, None);
    assert_eq!(s.hold, None);
    assert_eq!(s.room.unwrap().least(), Some(3));
}

#[test]
fn demand_and_room_null_when_not_read() {
    let s = status_with(|v| {
        v["demand"] = Value::Null;
        v["room"] = Value::Null;
        v["running"] = json!([]);
    })
    .unwrap();
    assert_eq!(s.demand, None);
    assert_eq!(s.room, None);
    assert_eq!(s.last_start(), None);
}

#[test]
fn versions_from_a_tehas_before_them_are_unknown() {
    let s = status_with(|v| {
        v.as_object_mut().unwrap().remove("versions");
    })
    .unwrap();
    assert_eq!(s.versions, None);
}

#[test]
fn versions_left_out_or_null_are_unknown_never_a_guess() {
    let s = status_with(|v| {
        v["versions"] = json!({
            "platform": {"release": "v0.25.1", "latest": null},
            "rukas": {"version": null, "latest": "v0.14.54", "behind": null}
        });
    })
    .unwrap();
    let v = s.versions.unwrap();
    assert_eq!(v.platform.release.as_deref(), Some("v0.25.1"));
    assert_eq!((v.platform.latest, v.platform.behind), (None, None));
    assert_eq!(v.rukas.version, None);
    assert_eq!(v.rukas.latest.as_deref(), Some("v0.14.54"));
    assert_eq!(v.rukas.behind, None);
}

#[test]
fn a_malformed_behind_is_refused() {
    let r = status_with(|v| {
        v["versions"] = json!({"platform": {}, "rukas": {"behind": "yes"}});
    });
    assert!(r.is_err());
}

#[test]
fn hold_why_is_an_open_word() {
    let s = status_with(|v| v["hold"]["why"] = json!("a-word-from-later")).unwrap();
    assert_eq!(s.hold.unwrap().why, "a-word-from-later");
}

#[test]
fn a_malformed_field_is_refused() {
    for change in [
        |v: &mut Value| v["time"] = json!("yesterday"),
        |v: &mut Value| v["age"] = json!(-1),
        |v: &mut Value| v["demand"]["waiting"] = json!("2"),
        |v: &mut Value| v["running"][0]["since"] = json!(null),
        |v: &mut Value| {
            v.as_object_mut().unwrap().remove("limit");
        },
    ] {
        assert!(status_with(change).is_err());
    }
}

// --- tehas limit ------------------------------------------------------------

#[test]
fn limit_show_is_status_limit_with_api_and_reason() {
    let l = LimitShow::parse(
        &json!({"api": 1, "state": "ok", "cycles": 0, "plan": false,
                "until": "2026-10-17T14:05:00Z", "reason": "draining"})
        .to_string(),
    )
    .unwrap();
    assert_eq!(l.limit.state, LimitState::Ok);
    assert_eq!(l.limit.cycles, Some(0));
    assert_eq!(l.limit.plan, Some(false));
    assert_eq!(l.limit.reason.as_deref(), Some("draining"));

    let none = LimitShow::parse(r#"{"api": 1, "state": "none"}"#).unwrap();
    assert_eq!(none.limit.state, LimitState::None);
}

fn set(cycles: u32, plan: bool, for_seconds: u32, reason: Option<&str>) -> LimitSet {
    LimitSet {
        cycles,
        plan,
        for_seconds,
        reason: reason.map(str::to_owned),
    }
}

#[test]
fn limit_set_arguments() {
    assert_eq!(
        set(2, true, 90, None).args().unwrap(),
        [
            "limit", "set", "--cycles", "2", "--plan", "on", "--for", "90"
        ]
    );
    assert_eq!(
        set(0, false, 90, Some("held for priority")).args().unwrap(),
        [
            "limit",
            "set",
            "--cycles",
            "0",
            "--plan",
            "off",
            "--for",
            "90",
            "--reason",
            "held for priority"
        ]
    );
}

#[test]
fn limit_set_refuses_no_expiry_and_a_reason_tehas_would_change() {
    assert_eq!(set(1, true, 0, None).args(), None);
    let long = "x".repeat(201);
    for bad in ["", "two\nlines", "tab\there", long.as_str()] {
        assert_eq!(set(1, true, 90, Some(bad)).args(), None, "{bad:?}");
    }
    assert!(set(1, true, 90, Some(&"x".repeat(200))).args().is_some());
}

// --- host/docs/api.md (tehas PR #317) ---------------------------------------

#[test]
fn api_md_api_example_is_not_yet_manageable() {
    let api = Api::parse(include_str!("../fixtures/api-md-api.json")).unwrap();
    assert_eq!(api.millwright, None);
    // tehas #299 alone has no limit: industry waits for #301.
    assert!(matches!(
        api.check_manageable(),
        Err(Error::Missing("limit"))
    ));
}

#[test]
fn api_md_status_example() {
    let s = Status::parse(include_str!("../fixtures/api-md-status.json")).unwrap();
    assert!(s.is_paused());
    assert_eq!(s.limit.state, LimitState::None);
    assert_eq!(s.hold.unwrap().why, "pause");
    let room = s.room.unwrap();
    assert_eq!(
        (room.cycles, room.max_awaiting, room.slice),
        (Some(0), None, Some(2))
    );
}

// --- tehas #301 (tehas PR #332): limit, drain, room.limit ---------------------

#[test]
fn api_md_limit_example() {
    let l = LimitShow::parse(include_str!("../fixtures/api-md-limit.json")).unwrap();
    assert_eq!(l.limit.state, LimitState::Ok);
    assert_eq!((l.limit.cycles, l.limit.plan), (Some(1), Some(false)));
    assert_eq!(l.limit.reason.as_deref(), Some("held for alpha"));
    assert!(l.limit.until.is_some());
}

#[test]
fn api_md_drain_example() {
    let d = Drain::parse(include_str!("../fixtures/api-md-drain.json")).unwrap();
    assert!(!d.drained);
    assert_eq!(d.running, [12]);
    assert_eq!(d.limit.state, LimitState::Ok);
    assert_eq!((d.limit.cycles, d.limit.plan), (Some(0), Some(false)));
    assert_eq!(d.limit.until, None, "a drain does not expire");
    assert_eq!(d.limit.reason.as_deref(), Some("draining"));
}

#[test]
fn a_drained_factory() {
    let d = Drain::parse(
        &json!({"api": 1, "drained": true, "running": [],
                "limit": {"state": "ok", "cycles": 0, "plan": false, "reason": "draining"}})
        .to_string(),
    )
    .unwrap();
    assert!(d.drained && d.running.is_empty());
}

#[test]
fn drain_must_say_api_1_and_be_whole() {
    let good = include_str!("../fixtures/api-md-drain.json");
    assert!(Drain::parse(&changed(good, |v| v["api"] = json!(2))).is_err());
    for field in ["drained", "running", "limit"] {
        let missing = changed(good, |v| {
            v.as_object_mut().unwrap().remove(field);
        });
        assert!(Drain::parse(&missing).is_err(), "{field}");
    }
}

#[test]
fn room_limit_is_read_and_not_the_factorys_own_room() {
    let s = status_with(|v| v["room"] = json!({"cycles": 3, "slice": 2, "limit": 0})).unwrap();
    let room = s.room.unwrap();
    assert_eq!(room.limit, Some(0));
    assert_eq!(room.least(), Some(2), "the limit does not count");
    let none = status_with(|v| v["room"] = json!({"cycles": 3})).unwrap();
    assert_eq!(none.room.unwrap().limit, None);
}

#[test]
fn the_limit_and_drain_features() {
    let api = Api::parse(&changed(API_JSON, |v| {
        v["features"] = json!([
            "status",
            "millwright-grant",
            "all-hands",
            "limit",
            "drain",
            "start-order",
            "host-message",
            "host-message-health",
            "refresh-pr",
            "refresh-pr-starts"
        ])
    }))
    .unwrap();
    api.check_manageable().unwrap();
    assert!(api.has("drain"));
}

/// tehas prints `room.cycles` and `room.maxAwaiting` below 0 when more run or
/// wait than the cap allows. That is no room, and the status still parses.
#[test]
fn status_room_below_zero_is_no_room() {
    let s =
        status_with(|v| v["room"] = json!({"cycles": -1, "maxAwaiting": -2, "slice": 3})).unwrap();
    let room = s.room.unwrap();
    assert_eq!((room.cycles, room.max_awaiting), (Some(0), Some(0)));
    assert_eq!(room.least(), Some(0));
}

#[test]
fn history_after_is_the_shape_of_tehas_history() {
    assert_eq!(
        history_after("0-1-1").unwrap(),
        ["history", "--json", "--after", "0-1-1"]
    );
    assert_eq!(
        history_after("1731-42-9").unwrap(),
        ["history", "--json", "--after", "1731-42-9"]
    );
}

/// The cursor reaches tehas as one argument of its own, so a word that is not
/// one is refused here rather than run as a question tehas would reject.
#[test]
fn history_after_refuses_what_is_not_a_cursor() {
    for bad in [
        "", "1-1", "1-1-1-1", "a-1-1", "1--1", "0-1-1 ", " 0-1-1", "--after", "$(x)", "1-1-1;rm",
        "-1-1-1", "1-1-1\n",
    ] {
        assert_eq!(history_after(bad), None, "{bad:?} was taken as a cursor");
    }
}

// --- tehas#1579 (tehas v0.25.0): where a run is, for the ticket page -------

#[test]
fn a_tehas_before_the_progress_fields_gives_none() {
    let s = status_with(|v| {
        v["running"] = json!([{"issue": 12, "since": "2026-10-17T11:20:00Z", "step": "ci"}]);
        v.as_object_mut().unwrap().remove("planning");
        v.as_object_mut().unwrap().remove("prototypes");
    })
    .unwrap();
    let r = &s.running[0];
    assert_eq!(
        (
            r.step_number,
            r.step_total,
            r.round,
            r.round_limit,
            r.step_since
        ),
        (None, None, None, None, None)
    );
    assert!(s.planning.is_empty());
    assert!(s.prototypes.is_empty());
}

#[test]
fn a_damaged_progress_field_is_none_and_the_status_still_reads() {
    let s = status_with(|v| {
        v["running"] = json!([{"issue": 12, "since": "2026-10-17T11:20:00Z",
            "stepNumber": "7", "stepTotal": 0, "round": -1, "roundLimit": 1.5,
            "stepSince": "soon"}]);
        v["planning"] = json!([{"issue": 7, "turn": 0}, {"issue": 8, "turn": 2, "since": 5},
            "junk", {"turn": 1}]);
        v["prototypes"] = json!({"issue": 21});
    })
    .unwrap();
    let r = &s.running[0];
    assert_eq!(
        (
            r.step_number,
            r.step_total,
            r.round,
            r.round_limit,
            r.step_since
        ),
        (None, None, None, None, None)
    );
    let turns: Vec<(u64, u32)> = s.planning.iter().map(|p| (p.issue, p.turn)).collect();
    assert_eq!(turns, [(8, 2)], "a turn of 0 or no issue is not a turn");
    assert_eq!(s.planning[0].since, None);
    assert!(s.prototypes.is_empty(), "a list that is not one is empty");
}

#[test]
fn history_issue_is_the_shape_of_tehas_history() {
    assert_eq!(
        history_issue(398).unwrap(),
        ["history", "--json", "--issue", "398"]
    );
    assert_eq!(
        history_issue(999_999_999).unwrap(),
        ["history", "--json", "--issue", "999999999"]
    );
    assert_eq!(history_issue(0), None);
    assert_eq!(history_issue(1_000_000_000), None);
}

#[test]
fn a_history_line_that_does_not_read_is_left_out() {
    let h = History::parse(
        r#"{"api": 1, "cycles": [
            {"kind": 7, "issue": 4},
            {"kind": "work"},
            {"kind": "work", "issue": 4, "stepNumber": "x", "ended": "never"}
        ]}"#,
    )
    .unwrap();
    assert_eq!(h.cycles.len(), 1);
    assert_eq!((h.cycles[0].step_number, h.cycles[0].ended), (None, None));
    assert_eq!(h.next, None);
}

#[test]
fn history_must_say_api_1() {
    assert!(History::parse(r#"{"api": 2, "cycles": []}"#).is_err());
    assert!(History::parse(r#"{"cycles": []}"#).is_err());
}

#[test]
fn history_lines_keep_each_line_as_it_came() {
    let h = factory_api::HistoryLines::parse(
        r#"{"api": 1, "cycles": [{"kind": "refresh", "x": 1}, 3], "next": "1-2-3"}"#,
    )
    .unwrap();
    assert_eq!(h.cycles, [json!({"kind": "refresh", "x": 1}), json!(3)]);
    assert_eq!(h.next.as_deref(), Some("1-2-3"));
    for none in [r#"{"api": 1}"#, r#"{"api": 1, "cycles": null}"#] {
        assert!(
            factory_api::HistoryLines::parse(none)
                .unwrap()
                .cycles
                .is_empty()
        );
    }
    for bad in [
        r#"{"api": 1, "cycles": "x"}"#,
        r#"{"api": 1, "cycles": {"issue": 1}}"#,
        r#"{"api": 1, "cycles": [], "next": 3}"#,
        r#"{"api": 2, "cycles": []}"#,
        r#"{"cycles": []}"#,
    ] {
        assert!(factory_api::HistoryLines::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_line_ended_when_its_ended_reads_as_a_time() {
    let at = |v: Value| factory_api::line_ended(&v).map(|t| t.timestamp());
    assert_eq!(at(json!({"ended": "1970-01-01T00:01:00Z"})), Some(60));
    assert_eq!(at(json!({"ended": "never"})), None);
    assert_eq!(at(json!({"ended": 5})), None);
    assert_eq!(at(json!({})), None);
    assert_eq!(at(json!("not an object")), None);
}

#[test]
fn speaks_v1_reads_only_the_version() {
    assert!(factory_api::speaks_v1(r#"{"api": 1, "cycles": "x"}"#));
    for no in [r#"{"api": 2}"#, r#"{"api": "1"}"#, "{}", "[]", "not json"] {
        assert!(!factory_api::speaks_v1(no), "{no}");
    }
}

#[test]
fn the_freeze_feature() {
    let api = Api::parse(&changed(API_JSON, |v| {
        v["features"] = json!(["status", "limit", "freeze"])
    }))
    .unwrap();
    assert!(api.has(FREEZE));
    assert!(!Api::parse(API_JSON).unwrap().has(FREEZE));
}

/// `tehas freeze` and `tehas thaw` take an issue and `--json`, nothing else.
#[test]
fn freeze_and_thaw_take_an_issue() {
    assert_eq!(freeze_args(12).unwrap(), ["freeze", "12", "--json"]);
    assert_eq!(thaw_args(12).unwrap(), ["thaw", "12", "--json"]);
    assert_eq!(freeze_args(0), None);
    assert_eq!(thaw_args(0), None);
}

/// Every field of the answer is needed: one left out is not read as false,
/// and another API version is refused.
#[test]
fn a_freeze_answer_needs_every_field() {
    let whole = r#"{"api": 1, "issue": 12, "running": false, "asked": false, "frozen": false}"#;
    let f = Freeze::parse(whole).unwrap();
    assert!(!f.running && !f.asked && !f.frozen);
    for field in ["issue", "running", "asked", "frozen"] {
        let text = changed(whole, |v| {
            v.as_object_mut().unwrap().remove(field);
        });
        assert!(Freeze::parse(&text).is_err(), "{field}");
    }
    assert!(Freeze::parse(&changed(whole, |v| v["api"] = json!(2))).is_err());
}

/// `cycle-writes` is a feature industry uses when a factory has it.
#[test]
fn the_cycle_writes_feature() {
    assert!(factory_api::OPTIONAL.contains(&CYCLE_WRITES));
    let api = Api::parse(&changed(API_JSON, |v| {
        v["features"] = json!(["status", "limit", "cycle-writes"])
    }))
    .unwrap();
    assert!(api.has(CYCLE_WRITES));
    assert!(!Api::parse(API_JSON).unwrap().has(CYCLE_WRITES));
}

/// The read asks for the cycles as JSON and never publishes, which writes.
#[test]
fn the_disk_cycles_arguments() {
    let args = factory_api::disk_cycles_args();
    assert_eq!(args, ["disk", "--cycles", "--json"]);
    assert!(!args.iter().any(|a| a == "--publish"));
}

const CYCLES: &str = r#"{"api": 1, "generatedAt": "2026-11-12T09:14:07Z", "filesystems": [],
 "cycles": {"state": "read", "list": [
   {"issue": 12, "container": "tehas-work-12", "writableBytes": 2100000000,
    "blockWrittenBytes": 900000000}]}}"#;

#[test]
fn a_whole_disk_cycles_answer_parses() {
    let d = DiskCycles::parse(CYCLES).unwrap();
    assert_eq!(
        d.cycles,
        Cycles::Read(vec![CycleWrites {
            issue: 12,
            container: "tehas-work-12".to_owned(),
            writable_bytes: Some(2_100_000_000),
            block_written_bytes: Some(900_000_000),
            why: None,
        }])
    );
    let none = changed(CYCLES, |v| v["cycles"]["list"] = json!([]));
    assert_eq!(
        DiskCycles::parse(&none).unwrap().cycles,
        Cycles::Read(vec![])
    );
    let unreadable =
        changed(
            CYCLES,
            |v| v["cycles"] = json!({"state": "unreadable", "why": "docker ps: no answer in 10 s"}),
        );
    assert_eq!(
        DiskCycles::parse(&unreadable).unwrap().cycles,
        Cycles::Unreadable {
            why: "docker ps: no answer in 10 s".to_owned()
        }
    );
}

/// A null figure with its reason is none, and null and left out are one.
#[test]
fn a_figure_tehas_could_not_read_is_none_with_its_reason() {
    for figure in ["writableBytes", "blockWrittenBytes"] {
        for gone in [true, false] {
            let text = changed(CYCLES, |v| {
                let c = &mut v["cycles"]["list"][0];
                if gone {
                    c.as_object_mut().unwrap().remove(figure);
                } else {
                    c[figure] = Value::Null;
                }
                c["why"] = json!(format!("{figure}: no figure"));
            });
            let Cycles::Read(list) = DiskCycles::parse(&text).unwrap().cycles else {
                panic!("{text}");
            };
            let c = &list[0];
            let value = if figure == "writableBytes" {
                c.writable_bytes
            } else {
                c.block_written_bytes
            };
            assert_eq!(value, None, "{text}");
            assert_eq!(
                c.why.as_deref(),
                Some(format!("{figure}: no figure").as_str())
            );
        }
    }
}

/// Anything that is not a whole reading is refused, never read as a cycle
/// that wrote nothing.
#[test]
fn a_disk_cycles_answer_that_is_not_whole_is_refused() {
    let refused: Vec<(&str, String)> = vec![
        ("api 2", changed(CYCLES, |v| v["api"] = json!(2))),
        (
            "no cycles",
            changed(CYCLES, |v| {
                v.as_object_mut().unwrap().remove("cycles");
            }),
        ),
        (
            "empty state",
            changed(CYCLES, |v| v["cycles"]["state"] = json!("")),
        ),
        (
            "state not a word",
            changed(CYCLES, |v| v["cycles"]["state"] = json!(1)),
        ),
        (
            "unreadable with a list",
            changed(CYCLES, |v| {
                v["cycles"]["state"] = json!("unreadable");
                v["cycles"]["why"] = json!("x");
            }),
        ),
        (
            "unreadable with no why",
            changed(CYCLES, |v| v["cycles"] = json!({"state": "unreadable"})),
        ),
        (
            "read with no list",
            changed(CYCLES, |v| v["cycles"] = json!({"state": "read"})),
        ),
        (
            "container of another issue",
            changed(CYCLES, |v| {
                v["cycles"]["list"][0]["container"] = json!("tehas-work-13")
            }),
        ),
        (
            "container of no cycle",
            changed(CYCLES, |v| {
                v["cycles"]["list"][0]["container"] = json!("acme-web-docs")
            }),
        ),
        (
            "issue 0",
            changed(CYCLES, |v| {
                v["cycles"]["list"][0]["issue"] = json!(0);
                v["cycles"]["list"][0]["container"] = json!("tehas-work-0");
            }),
        ),
        (
            "issue past ISSUE_MAX",
            changed(CYCLES, |v| {
                v["cycles"]["list"][0]["issue"] = json!(factory_api::ISSUE_MAX + 1);
                v["cycles"]["list"][0]["container"] =
                    json!(format!("tehas-work-{}", factory_api::ISSUE_MAX + 1));
            }),
        ),
        (
            "null figure with no why",
            changed(CYCLES, |v| {
                v["cycles"]["list"][0]["blockWrittenBytes"] = Value::Null
            }),
        ),
        (
            "null figure with an empty why",
            changed(CYCLES, |v| {
                v["cycles"]["list"][0]["writableBytes"] = Value::Null;
                v["cycles"]["list"][0]["why"] = json!(" ");
            }),
        ),
        (
            "negative figure",
            changed(CYCLES, |v| {
                v["cycles"]["list"][0]["blockWrittenBytes"] = json!(-1)
            }),
        ),
        (
            "issue listed twice",
            changed(CYCLES, |v| {
                let c = v["cycles"]["list"][0].clone();
                v["cycles"]["list"].as_array_mut().unwrap().push(c);
            }),
        ),
    ];
    for (what, text) in refused {
        assert!(DiskCycles::parse(&text).is_err(), "{what}: {text}");
    }
}

// --- status-previews: each open pull request's preview ----------------------

#[test]
fn a_tehas_without_previews_says_none() {
    let s = status_with(|_| {}).unwrap();
    assert_eq!(s.previews, None, "the field left out is not an empty list");
    assert!(factory_api::OPTIONAL.contains(&factory_api::STATUS_PREVIEWS));
    assert!(!factory_api::NEEDED.contains(&factory_api::STATUS_PREVIEWS));
}

#[test]
fn previews_read_with_an_address_only_while_serving() {
    let s = status_with(|v| {
        v["previews"] = json!([
            {"number": 512, "state": "serving", "url": "https://uat-512.example.org/"},
            {"number": 511, "state": "building"},
            {"number": 509, "state": "build-failed", "url": null, "extra": 1},
        ]);
    })
    .unwrap();
    let got: Vec<(u64, &str, Option<&str>)> = s
        .previews
        .as_deref()
        .unwrap()
        .iter()
        .map(|p| (p.number, p.state.as_str(), p.url.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            (512, "serving", Some("https://uat-512.example.org/")),
            (511, "building", None),
            (509, "build-failed", None),
        ]
    );
    let none = status_with(|v| v["previews"] = json!([])).unwrap();
    assert_eq!(none.previews, Some(Vec::new()));
}

#[test]
fn a_damaged_preview_list_is_none_and_the_status_still_reads() {
    let good = json!({"number": 512, "state": "serving", "url": "https://uat-512.example.org/"});
    let damaged = [
        json!({"number": 512}),
        json!([{"number": 0, "state": "building"}]),
        json!([{"number": "512", "state": "building"}]),
        json!([{"number": 512, "state": ""}]),
        json!([{"number": 512, "state": "Serving"}]),
        json!([{"number": 512, "state": "up and running"}]),
        json!([{"number": 512, "state": "serving"}]),
        json!([{"number": 512, "state": "serving", "url": "http://uat-512.example.org/"}]),
        json!([{"number": 512, "state": "serving", "url": "https:///x"}]),
        json!([{"number": 512, "state": "serving", "url": "https://a b/"}]),
        json!([{"number": 512, "state": "serving", "url": "https://x/\"><script>"}]),
        json!([{"number": 512, "state": "serving", "url": "https://user@evil.example/"}]),
        json!([{"number": 512, "state": "serving", "url": 7}]),
        json!([{"number": 512, "state": "building", "url": "https://uat-512.example.org/"}]),
        json!([good.clone(), "junk"]),
        json!([good.clone(), good.clone()]),
    ];
    for d in damaged {
        let s = status_with(|v| v["previews"] = d.clone()).unwrap();
        assert_eq!(s.previews, None, "{d}");
    }
}

/// The vendored busy sample carries previews from tehas 1.0. A list that
/// does not read is none, not an error, so the sample's is asserted here:
/// otherwise a change to the shape would pass every test unseen.
#[test]
fn the_vendored_previews_read() {
    let busy = include_str!("../../../../vendor/tehas/api/status.busy.json");
    let s = factory_api::Status::parse(busy).unwrap();
    let got: Vec<(u64, &str, Option<&str>)> = s
        .previews
        .as_deref()
        .expect("the busy sample's previews read")
        .iter()
        .map(|p| (p.number, p.state.as_str(), p.url.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            (31, "serving", Some("https://uat-31.example.org/")),
            (30, "building", None),
        ]
    );
}

/// tehas 1.0 says whether it runs as a lab (`testFeatures.lab`). Industry
/// does not read it, and the status still reads.
#[test]
fn the_vendored_lab_status_reads() {
    let lab = include_str!("../../../../vendor/tehas/api/status.lab.json");
    factory_api::Status::parse(lab).unwrap();
}
