//! The factory API's JSON, parsed from the examples in tehas's
//! `docs/specs/2026-10-17-factories.md` (copied verbatim into `tests/fixtures/`).
//! The other cases change one field of those examples, as agreed with the
//! session building tehas #299 to #301.

use crate::{
    Api, CYCLE_WRITES, CycleWrites, Cycles, DiskCycles, Drain, Error, History, LimitSet, LimitShow,
    LimitState, Status, history_after, history_issue,
};
use serde_json::{Value, json};

const API_JSON: &str = include_str!("../../tests/fixtures/api.json");
const STATUS_JSON: &str = include_str!("../../tests/fixtures/status.json");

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
    assert_eq!(api.repo, "acme/tehas");
    assert_eq!(api.millwright.as_deref(), Some("tehas-millwright"));
    assert!(api.has("host-start"));
    api.check_manageable().unwrap();
}

#[test]
fn api_millwright_null_or_left_out_is_none() {
    let null = Api::parse(&changed(API_JSON, |v| {
        v["millwright"] = Value::Null;
    }))
    .unwrap();
    assert_eq!(null.millwright, None);
    let out = Api::parse(&changed(API_JSON, |v| {
        let o = v.as_object_mut().unwrap();
        o.remove("millwright");
    }))
    .unwrap();
    assert_eq!(out.millwright, None);
}

/// tehas 1.0 renamed `api.fixer` to `api.millwright` (`renames-1.0.tsv`),
/// and industry manages tehas 1.x only, so the old name is not read.
#[test]
fn api_fixer_is_not_read_as_the_millwright() {
    let api = Api::parse(&changed(API_JSON, |v| {
        v.as_object_mut().unwrap().remove("millwright");
        v["fixer"] = json!("old-login");
    }))
    .unwrap();
    assert_eq!(api.millwright, None);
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
    assert_eq!(api.repo, "acme/tehas");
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
    assert_eq!(
        s.time(),
        s.time,
        "the time a caller reads is the file's own"
    );
    assert_eq!(s.age, 40);
    assert!(!s.stale);
    assert_eq!(s.state, "pass");
    assert!(s.reasons.is_empty());
    assert!(!s.is_paused());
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
fn the_host_flag_pauses_and_the_label_does_not() {
    assert!(
        status_with(|v| v["paused"]["local"] = json!(true))
            .unwrap()
            .is_paused()
    );
    assert!(
        !status_with(|v| v["paused"]["label"] = json!(true))
            .unwrap()
            .is_paused()
    );
}

#[test]
fn pause_label_left_out_is_false() {
    let s = status_with(|v| {
        v["paused"].as_object_mut().unwrap().remove("label");
    })
    .unwrap();
    assert!(!s.paused.label);
    assert!(!s.is_paused());
}

#[test]
fn pause_label_keeps_its_value_and_pauses_nothing() {
    let s = status_with(|v| v["paused"]["label"] = json!(true)).unwrap();
    assert!(s.paused.label);
    assert!(!s.is_paused());
}

#[test]
fn stale_is_read() {
    assert!(status_with(|v| v["stale"] = json!(true)).unwrap().stale);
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
        v["running"][0].as_object_mut().unwrap().remove("progress");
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

/// A running cycle that prints its start reads its age, and the status
/// says when the newest cycle began.
#[test]
fn a_running_cycle_with_a_start_reads_its_age() {
    let s = Status::parse(STATUS_JSON).unwrap();
    assert_eq!(s.running.len(), 1);
    assert_eq!(
        s.running[0].since.map(|t| t.timestamp()),
        Some(unix("2026-10-17T11:20:00Z"))
    );
    assert_eq!(
        s.last_start().map(|t| t.timestamp()),
        Some(unix("2026-10-17T11:20:00Z"))
    );
}

/// The schema lets a running cycle print null for `since`: the factory
/// cannot read when it began. That is one running cycle with no age, not
/// a status that does not read: the rest of the status and the other
/// fields of the cycle's row stay alive, and a row that leaves the field
/// out reads the same way (tehas-industry#2838).
#[test]
fn a_running_cycle_with_no_start_keeps_the_status_alive() {
    let s = status_with(|v| {
        v["running"] = json!([
            {"issue": 13, "since": null, "cycle": "13-1", "how": "hand",
             "progress": {"step": "ci", "stepNumber": 2, "stepTotal": 5}},
            {"issue": 14, "cycle": "14-1", "how": "approved"},
        ]);
    })
    .unwrap();
    assert_eq!(s.running.len(), 2);
    let r = &s.running[0];
    assert_eq!(r.issue, 13);
    assert_eq!(r.since, None);
    assert_eq!(r.cycle.as_deref(), Some("13-1"));
    assert_eq!(r.how, Some(crate::How::Hand));
    assert_eq!(r.step.as_deref(), Some("ci"));
    assert_eq!((r.step_number, r.step_total), (Some(2), Some(5)));
    let r = &s.running[1];
    assert_eq!(r.issue, 14);
    assert_eq!(r.since, None);
    assert_eq!(r.cycle.as_deref(), Some("14-1"));
    assert_eq!(r.how, Some(crate::How::Approved));
    // A cycle with no age started no one knows when: it is no last start.
    assert_eq!(s.last_start(), None);
    // The status around it reads whole: one cycle with no age costs the
    // loop neither the factory nor its demand.
    assert_eq!(s.time.timestamp(), unix("2026-10-17T13:59:40Z"));
    assert_eq!(s.demand.unwrap().waiting, 2);
    assert!(!s.stale);
}

/// A start that is there and does not read is none too: the age of a
/// cycle shown to a person is never a reason to refuse the status.
#[test]
fn a_running_cycle_with_a_start_that_does_not_read_has_no_age() {
    let s = status_with(|v| {
        v["running"] = json!([{"issue": 12, "since": "yesterday"}]);
    })
    .unwrap();
    assert_eq!(s.running[0].since, None);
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

/// tehas 2.1 names the cycles' harness `harness` where 2.0 said `rukas`,
/// adds its name, commit and image, and a `manager` beside it. Both read
/// into the same `rukas`; what 2.1 adds is not read.
#[test]
fn the_harness_of_a_2_1_factory_reads_as_the_rukas_of_a_2_0_one() {
    let old = status_with(|v| {
        v["versions"] = json!({
            "platform": {"release": "v0.25.1"},
            "rukas": {"version": "v0.14.53", "latest": "v0.14.54", "behind": true}
        });
    })
    .unwrap();
    let new = status_with(|v| {
        v["versions"] = json!({
            "platform": {"release": "v0.25.1"},
            "harness": {
                "name": "pi-rukas", "version": "v0.14.53", "commit": "9b3e7d1",
                "image": "tehas/pi-rukas:uid1000", "latest": "v0.14.54", "behind": true
            },
            "manager": {"name": null, "version": null}
        });
    })
    .unwrap();
    let (old, new) = (old.versions.unwrap(), new.versions.unwrap());
    assert_eq!(new.rukas.version.as_deref(), Some("v0.14.53"));
    assert_eq!(new.rukas.latest.as_deref(), Some("v0.14.54"));
    assert_eq!(new.rukas.behind, Some(true));
    assert_eq!(old, new);
}

/// A status that names the harness twice, once each way, is not guessed
/// at: it is refused, as any other field given twice.
#[test]
fn a_status_with_both_rukas_and_harness_is_refused() {
    let e = status_with(|v| {
        v["versions"] = json!({
            "platform": {},
            "rukas": {"version": "v0.14.52"},
            "harness": {"version": "v0.14.53"}
        });
    })
    .unwrap_err();
    assert!(e.to_string().contains("duplicate field `rukas`"), "{e}");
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
    let api = Api::parse(include_str!("../../tests/fixtures/api-md-api.json")).unwrap();
    assert_eq!(api.millwright, None);
    // tehas #299 alone has no limit: industry waits for #301.
    assert!(matches!(
        api.check_manageable(),
        Err(Error::Missing("limit"))
    ));
}

#[test]
fn api_md_status_example() {
    let s = Status::parse(include_str!("../../tests/fixtures/api-md-status.json")).unwrap();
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
    let l = LimitShow::parse(include_str!("../../tests/fixtures/api-md-limit.json")).unwrap();
    assert_eq!(l.limit.state, LimitState::Ok);
    assert_eq!((l.limit.cycles, l.limit.plan), (Some(1), Some(false)));
    assert_eq!(l.limit.reason.as_deref(), Some("held for alpha"));
    assert!(l.limit.until.is_some());
}

#[test]
fn api_md_drain_example() {
    let d = Drain::parse(include_str!("../../tests/fixtures/api-md-drain.json")).unwrap();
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
    let good = include_str!("../../tests/fixtures/api-md-drain.json");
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
            "limit",
            "drain",
            "start-order",
            "host-message",
            "host-message-health",
            "refresh-pr",
            "refresh-pr-starts",
            "host-start",
            "history",
            "mcp-dashboard-keys",
            "state-move",
            "clean",
            "disk",
            "cycle-writes",
            "settings-rules",
            "status-previews",
            "answer",
            "question"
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

// --- Where a run is, for the ticket page: under `progress` only ----------

/// The step fields come only from `progress`. The same fields at the top, as
/// tehas before 1.0 gave them, are not read, and what `progress` gives wins.
#[test]
fn the_step_comes_only_from_progress() {
    let s = status_with(|v| {
        v["running"] = json!([
            {"issue": 12, "since": "2026-10-17T11:20:00Z", "step": "ci", "stepNumber": 3},
            {"issue": 13, "since": "2026-10-17T11:20:00Z", "step": "ci", "round": 4,
             "progress": {"step": "review", "stepNumber": 7, "stepTotal": 9}}
        ]);
        v.as_object_mut().unwrap().remove("planning");
    })
    .unwrap();
    let r = &s.running[0];
    assert_eq!((r.step.as_deref(), r.step_number), (None, None));
    let r = &s.running[1];
    assert_eq!(
        (r.step.as_deref(), r.step_number, r.step_total, r.round),
        (Some("review"), Some(7), Some(9), None)
    );
    assert_eq!(s.planning, Some(Vec::new()));

    let h = History::parse(
        r#"{"api": 1, "runs": [
            {"kind": "work", "issue": 4, "step": "ci", "cap": "disk",
             "progress": {"step": "develop", "cap": "other", "turn": 2}}
        ]}"#,
    )
    .unwrap();
    let c = &h.cycles[0];
    assert_eq!(c.step.as_deref(), Some("develop"));
    assert_eq!(
        c.cap.as_deref(),
        Some("disk"),
        "a field outside progress stays"
    );
    assert_eq!(c.turn, None, "progress gives only its own fields");
}

#[test]
fn a_damaged_progress_field_is_none_and_the_status_still_reads() {
    let s = status_with(|v| {
        v["running"] = json!([{"issue": 12, "since": "2026-10-17T11:20:00Z",
            "progress": {"stepNumber": "7", "stepTotal": 0, "round": -1, "roundLimit": 1.5,
            "stepSince": "soon"}}]);
        v["planning"] = json!([{"issue": 8, "turn": 2, "since": 5}]);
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
    assert_eq!(turns(&s), [(8, 2)]);
    assert_eq!(
        s.planning.unwrap()[0].since,
        None,
        "a since that does not read is none"
    );
}

/// Planning turns left out are none running: some empty list.
#[test]
fn planning_left_out_is_no_turn() {
    let s = status_with(|v| {
        v.as_object_mut().unwrap().remove("planning");
    })
    .unwrap();
    assert_eq!(s.planning, Some(Vec::new()));
}

/// A planning list whose every item reads is read whole, in its order.
#[test]
fn planning_that_reads_is_the_list() {
    let s = status_with(|v| {
        v["planning"] = json!([{"issue": 8, "turn": 2}, {"issue": 9, "turn": 1,
            "since": "2026-10-17T11:20:00Z"}]);
    })
    .unwrap();
    let turns: Vec<(u64, u32)> = turns(&s);
    assert_eq!(turns, [(8, 2), (9, 1)]);
}

/// Planning that is there and does not read whole (not a list, null, or
/// one item that does not read) is not read, never a shorter list or none,
/// and the rest of the status still reads.
#[test]
fn planning_that_does_not_read_is_not_read_and_the_status_still_reads() {
    let good = json!({"issue": 8, "turn": 2});
    let whole = status_with(|v| v["planning"] = json!([good])).unwrap();
    for bad in [
        json!([good, {"issue": 7, "turn": 0}]),
        json!([good, {"turn": 1}]),
        json!([good, "junk"]),
        json!(null),
        json!(good),
        json!("x"),
        json!(3),
    ] {
        let s = status_with(|v| v["planning"] = bad.clone()).unwrap();
        assert_eq!(s.planning, None, "{bad}");
        let rest = Status {
            planning: None,
            ..whole.clone()
        };
        assert_eq!(s, rest, "{bad}: the rest of the status reads as it did");
    }
}

fn turns(s: &Status) -> Vec<(u64, u32)> {
    let planning = s.planning.as_deref().expect("planning read");
    planning.iter().map(|p| (p.issue, p.turn)).collect()
}

/// A history line that does not read makes the history unreadable, so a
/// reader holding a cursor never moves it past a line it did not see; runs
/// that are not a list are no history, and runs left out are none either,
/// since tehas always prints them.
#[test]
fn a_history_line_that_does_not_read_makes_the_history_unreadable() {
    let good = r#"{"kind": "work", "issue": 4}"#;
    assert_eq!(
        History::parse(&format!(r#"{{"api": 1, "runs": [{good}, {good}]}}"#))
            .unwrap()
            .cycles
            .len(),
        2
    );
    for bad in [
        r#"{"kind": "work"}"#,
        r#"{"kind": 7, "issue": 4}"#,
        r#"{"kind": "work", "issue": "4"}"#,
        "7",
    ] {
        let got = History::parse(&format!(r#"{{"api": 1, "runs": [{good}, {bad}]}}"#));
        assert!(got.is_err(), "{bad}: {got:?}");
    }
    for bad in [
        r#"{"api": 1, "runs": null}"#,
        r#"{"api": 1, "runs": {"kind": "work", "issue": 4}}"#,
        r#"{"api": 1}"#,
    ] {
        assert!(History::parse(bad).is_err(), "{bad}");
    }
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

/// A line that reads keeps a damaged optional field as none.
#[test]
fn a_damaged_field_of_a_history_line_is_none() {
    let h = History::parse(
        r#"{"api": 1, "runs": [
            {"kind": "work", "issue": 4, "progress": {"stepNumber": "x"}, "ended": "never"}
        ]}"#,
    )
    .unwrap();
    assert_eq!(h.cycles.len(), 1);
    assert_eq!((h.cycles[0].step_number, h.cycles[0].ended), (None, None));
    assert_eq!(h.next, None);
}

#[test]
fn history_must_say_api_1() {
    assert!(History::parse(r#"{"api": 2, "runs": []}"#).is_err());
    assert!(History::parse(r#"{"runs": []}"#).is_err());
}

/// The refused-read decides by `outcome` and `step`, so one that is there
/// and does not read fails the line: left as none, a cycle that cannot say
/// would pass as one that says nothing happened.
#[test]
fn a_line_whose_outcome_or_step_does_not_read_fails_the_history() {
    for bad in [
        // `step` comes under `progress`, where tehas gives it.
        r#"{"api": 1, "runs": [{"kind": "work", "issue": 3, "progress": {"step": 5}}]}"#,
        r#"{"api": 1, "runs": [{"kind": "work", "issue": 3, "progress": {"step": []}}]}"#,
        r#"{"api": 1, "runs": [{"kind": "work", "issue": 3, "outcome": 5}]}"#,
        r#"{"api": 1, "runs": [{"kind": "work", "issue": 3, "outcome": {"x": 1}}]}"#,
    ] {
        assert!(History::parse(bad).is_err(), "{bad}");
    }
    // Left out or null as tehas gives a field with no value is still none.
    let h = History::parse(
        r#"{"api": 1, "runs": [{"kind": "work", "issue": 3, "progress": {"step": null}, "outcome": null}]}"#,
    )
    .unwrap();
    assert_eq!(
        (h.cycles[0].step.as_deref(), h.cycles[0].outcome.as_deref()),
        (None, None)
    );
}

#[test]
fn history_lines_keep_each_line_as_it_came() {
    let h = crate::HistoryLines::parse(
        r#"{"api": 1, "runs": [{"kind": "refresh", "x": 1}, 3], "next": "1-2-3"}"#,
    )
    .unwrap();
    assert_eq!(h.cycles, [json!({"kind": "refresh", "x": 1}), json!(3)]);
    assert_eq!(h.next.as_deref(), Some("1-2-3"));
    // tehas always gives `runs`: left out, null or not a list, the lines do
    // not read, as in `History::parse`.
    for bad in [
        r#"{"api": 1}"#,
        r#"{"api": 1, "runs": null}"#,
        r#"{"api": 1, "runs": "x"}"#,
        r#"{"api": 1, "runs": {"issue": 1}}"#,
        r#"{"api": 1, "runs": [], "next": 3}"#,
        r#"{"api": 2, "runs": []}"#,
        r#"{"runs": []}"#,
    ] {
        assert!(crate::HistoryLines::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_line_ended_when_its_ended_reads_as_a_time() {
    let at = |v: Value| crate::line_ended(&v).map(|t| t.timestamp());
    assert_eq!(at(json!({"ended": "1970-01-01T00:01:00Z"})), Some(60));
    assert_eq!(at(json!({"ended": "never"})), None);
    assert_eq!(at(json!({"ended": 5})), None);
    assert_eq!(at(json!({})), None);
    assert_eq!(at(json!("not an object")), None);
}

#[test]
fn speaks_v1_reads_only_the_version() {
    assert!(crate::speaks_v1(r#"{"api": 1, "cycles": "x"}"#));
    for no in [r#"{"api": 2}"#, r#"{"api": "1"}"#, "{}", "[]", "not json"] {
        assert!(!crate::speaks_v1(no), "{no}");
    }
}

/// `cycle-writes` is a feature industry needs.
#[test]
fn the_cycle_writes_feature() {
    assert!(crate::NEEDED.contains(&CYCLE_WRITES));
    let api = Api::parse(&changed(API_JSON, |v| {
        v["features"] = json!(["status", "limit", "cycle-writes"])
    }))
    .unwrap();
    assert!(api.has(CYCLE_WRITES));
}

/// The read asks for the cycles as JSON and never publishes, which writes.
#[test]
fn the_disk_cycles_arguments() {
    let args = crate::disk_cycles_args();
    assert_eq!(args, ["disk", "--cycles", "--json"]);
    assert!(!args.iter().any(|a| a == "--publish"));
}

const CYCLES: &str = r#"{"api": 1, "time": "2026-11-12T09:14:07Z", "filesystems": [],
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
                v["cycles"]["list"][0]["issue"] = json!(crate::ISSUE_MAX + 1);
                v["cycles"]["list"][0]["container"] =
                    json!(format!("tehas-work-{}", crate::ISSUE_MAX + 1));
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
    assert!(crate::NEEDED.contains(&crate::STATUS_PREVIEWS));
    assert!(!crate::OPTIONAL.contains(&crate::STATUS_PREVIEWS));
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

// --- held: what waits for a person ------------------------------------------

/// The list is the factory's, in its order: a word industry does not know is
/// a row like the others, and so is a second one of an issue.
#[test]
fn held_is_the_factorys_list() {
    let row = |issue: u64, why: &str| json!({"issue": issue, "why": why, "text": "a", "clear": ""});
    let rows = json!([row(8, "parked"), row(3, "of-tomorrow"), row(8, "account")]);
    let held = status_with(|v| v["held"] = rows).unwrap().held.unwrap();
    let got: Vec<_> = held.iter().map(|h| (h.issue.get(), &*h.why)).collect();
    assert_eq!(got, [(8, "parked"), (3, "of-tomorrow"), (8, "account")]);
}

/// A list that is left out or does not read whole was not read, and the rest
/// of the status still reads.
#[test]
fn held_that_does_not_read_is_not_read() {
    let good = json!({"issue": 8, "why": "parked", "text": "a", "clear": "b"});
    let left_out = status_with(|v| {
        v.as_object_mut().unwrap().remove("held");
    })
    .unwrap();
    assert_eq!(left_out.held, None, "left out");
    for bad in [
        json!(null),
        json!(good),
        json!("x"),
        json!([good, "junk"]),
        json!([good, {"issue": 0, "why": "parked", "text": "a", "clear": "b"}]),
        json!([good, {"issue": 7, "why": "parked", "text": "a"}]),
        json!([good, {"issue": 7, "why": 1, "text": "a", "clear": "b"}]),
    ] {
        let s = status_with(|v| v["held"] = bad.clone()).unwrap();
        assert_eq!(s, left_out, "{bad}");
    }
}

/// The schema of the vendored release asks for the list in every status, and
/// its busy sample has one that reads.
#[test]
fn the_vendored_held_reads() {
    let schema = include_str!("../../../../vendor/tehas/api/status.schema.json");
    let schema: serde_json::Value = serde_json::from_str(schema).unwrap();
    let required = schema["required"].as_array().unwrap();
    assert!(required.contains(&json!("held")), "{required:?}");
    let busy = include_str!("../../../../vendor/tehas/api/status.busy.json");
    let s = crate::Status::parse(busy).unwrap();
    assert!(!s.held.expect("the busy sample's list reads").is_empty());
}

/// The vendored busy sample carries previews from tehas 1.0. A list that
/// does not read is none, not an error, so the sample's is asserted here:
/// otherwise a change to the shape would pass every test unseen.
#[test]
fn the_vendored_previews_read() {
    let busy = include_str!("../../../../vendor/tehas/api/status.busy.json");
    let s = crate::Status::parse(busy).unwrap();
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
    crate::Status::parse(lab).unwrap();
}
