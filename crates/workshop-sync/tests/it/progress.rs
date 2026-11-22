//! The progress line of the ticket page (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "The progress line"): which
//! stage is where, and what the detail box says, for each state of the
//! spec's table and of its builder's calls. What the factory does not report
//! is left out, never guessed.

use chrono::{DateTime, Utc};
use factory_api::{Cycle, CycleKind, Planning, Running};
use queue::ticket::{Hold, Ticket};
use serde_json::{Value, json};
use workshop_sync::progress::{self, Facts, Lab, Place, Pr};

const T0: i64 = 1_762_300_000;

fn at(s: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(s, 0).unwrap()
}

fn facts(now: &Ticket) -> Facts<'_> {
    Facts {
        now,
        shipped: false,
        closed_by: None,
        closed_at: None,
        planning_labels: false,
        prototype: None,
        place: None,
        epic: None,
        run: None,
        turn: None,
        history: None,
        pr: None,
        milestone: None,
        tokens: None,
    }
}

fn running() -> Running {
    Running {
        issue: 398,
        since: at(T0),
        step: Some("lens-review".to_owned()),
        step_number: Some(9),
        step_total: Some(11),
        round: Some(2),
        round_limit: Some(3),
        step_since: Some(at(T0 + 3600)),
    }
}

fn line(kind: CycleKind, started: i64, ended: i64) -> Cycle {
    Cycle {
        kind,
        issue: 398,
        started: Some(at(started)),
        ended: Some(at(ended)),
        status: None,
        outcome: None,
        pr: None,
        step: None,
        step_number: None,
        step_total: None,
        round: None,
        turn: None,
        cap: None,
        parked: None,
        park_reason: None,
        failure_kind: None,
        provider: None,
    }
}

fn plan(turn: u32, started: i64, ended: i64) -> Cycle {
    Cycle {
        turn: Some(turn),
        ..line(CycleKind::Plan, started, ended)
    }
}

/// Three planning turns of 10, 20 and 11 minutes.
fn planned() -> Vec<Cycle> {
    vec![
        plan(1, T0, T0 + 600),
        plan(2, T0 + 1000, T0 + 2200),
        plan(3, T0 + 3000, T0 + 3660),
    ]
}

fn pr() -> Pr {
    Pr {
        number: 461,
        url: "https://github.com/acme/acme-web/pull/461".to_owned(),
        merged_by: Some("janit".to_owned()),
        merged_at: Some(T0 + 9000),
    }
}

fn shown(f: &Facts<'_>) -> Value {
    serde_json::to_value(progress::line(f)).unwrap()
}

fn marks(v: &Value) -> Vec<String> {
    v["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["mark"].as_str().unwrap().to_owned())
        .collect()
}

fn facts_under(v: &Value) -> Vec<String> {
    v["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["fact"]["text"].as_str().unwrap().to_owned())
        .collect()
}

/// Every part of the box, each row flattened.
fn parts(v: &Value) -> Vec<Value> {
    v["detail"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|r| r.as_array().unwrap().clone())
        .collect()
}

fn part<'a>(all: &'a [Value], kind: &str) -> Option<&'a Value> {
    all.iter().find(|p| p["kind"] == kind)
}

fn what(v: &Value) -> String {
    part(&parts(v), "what")
        .map(|p| p["text"].as_str().unwrap().to_owned())
        .unwrap_or_default()
}

#[test]
fn the_stages_are_the_dashboards_with_building_named_production() {
    let v = shown(&facts(&Ticket::NotReady));
    let names: Vec<&str> = v["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "Prototype",
            "In line",
            "Blueprint",
            "Production",
            "Review",
            "Shipped"
        ]
    );
}

#[test]
fn prototype_a_prototype_is_up() {
    let lab = Lab {
        url: Some("https://lab-398.acme-web.example.org/".to_owned()),
        built_at: Some(T0),
    };
    let f = Facts {
        prototype: Some(&lab),
        ..facts(&Ticket::NotReady)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["now", "todo", "todo", "todo", "todo", "todo"]);
    assert_eq!(facts_under(&v)[0], "in the lab");
    assert_eq!(v["detail"]["at"], 0);
    assert_eq!(v["detail"]["tone"], "proto");
    assert_eq!(what(&v), "A prototype is up");
    let p = parts(&v);
    assert_eq!(
        part(&p, "link").unwrap()["href"],
        "https://lab-398.acme-web.example.org/"
    );
    assert_eq!(part(&p, "ago").unwrap()["at"], T0);
}

#[test]
fn a_prototype_whose_time_or_address_is_not_known_leaves_them_out() {
    let lab = Lab {
        url: None,
        built_at: None,
    };
    let f = Facts {
        prototype: Some(&lab),
        ..facts(&Ticket::NotReady)
    };
    let p = parts(&shown(&f));
    assert!(part(&p, "link").is_none(), "{p:?}");
    assert!(part(&p, "ago").is_none(), "{p:?}");
}

#[test]
fn no_prototype_is_dashed_and_says_none() {
    let v = shown(&facts(&Ticket::Queued));
    assert_eq!(marks(&v)[0], "skip");
    assert_eq!(facts_under(&v)[0], "none");
}

#[test]
fn not_assigned_and_no_prototype_has_a_box_of_its_own_on_no_stage() {
    let v = shown(&facts(&Ticket::NotReady));
    assert_eq!(marks(&v), ["skip", "todo", "todo", "todo", "todo", "todo"]);
    assert_eq!(v["detail"]["at"], Value::Null);
    assert_eq!(v["detail"]["tone"], "idle");
    assert_eq!(what(&v), "Not assigned to be worked on yet");
}

#[test]
fn in_line_its_place_and_the_tickets_ahead() {
    let place = Place {
        at: 3,
        ahead: vec![401, 402],
    };
    let f = Facts {
        place: Some(&place),
        ..facts(&Ticket::Queued)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["skip", "now", "todo", "todo", "todo", "todo"]);
    assert_eq!(facts_under(&v)[1], "3rd");
    assert_eq!(v["detail"]["at"], 1);
    assert_eq!(v["detail"]["tone"], "line");
    assert_eq!(what(&v), "3rd in line");
    let p = parts(&v);
    assert_eq!(part(&p, "issues").unwrap()["issues"], json!([401, 402]));
    assert!(part(&p, "since").is_none(), "no time is shown for a wait");
}

#[test]
fn in_line_with_many_ahead_links_a_few_and_counts_the_rest() {
    let place = Place {
        at: 12,
        ahead: (1..=11).collect(),
    };
    let f = Facts {
        place: Some(&place),
        ..facts(&Ticket::Queued)
    };
    let v = shown(&f);
    assert_eq!(what(&v), "12th in line");
    let p = parts(&v);
    let issues = part(&p, "issues").unwrap();
    assert_eq!(issues["issues"], json!([1, 2, 3, 4, 5]));
    assert_eq!(issues["more"], 6);
}

#[test]
fn in_line_without_a_place_says_so_and_names_none() {
    let v = shown(&facts(&Ticket::Queued));
    assert_eq!(what(&v), "In line");
    assert_eq!(facts_under(&v)[1], "");
    assert!(part(&parts(&v), "issues").is_none());
}

#[test]
fn ordinals_read_as_english() {
    for (n, word) in [
        (1, "1st"),
        (2, "2nd"),
        (3, "3rd"),
        (4, "4th"),
        (11, "11th"),
        (12, "12th"),
        (13, "13th"),
        (21, "21st"),
        (102, "102nd"),
        (111, "111th"),
    ] {
        assert_eq!(progress::ordinal(n), word);
    }
}

#[test]
fn planning_a_turn_runs() {
    let turn = Planning {
        issue: 398,
        turn: 2,
        since: Some(at(T0)),
    };
    let f = Facts {
        turn: Some(&turn),
        ..facts(&Ticket::Planning)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["skip", "done", "now", "todo", "todo", "todo"]);
    assert_eq!(facts_under(&v), ["none", "", "turn 2", "", "", ""]);
    assert_eq!(v["detail"]["at"], 2);
    assert_eq!(v["detail"]["tone"], "plan");
    assert_eq!(what(&v), "Drafting the plan");
    let p = parts(&v);
    assert_eq!(part(&p, "value").unwrap()["value"], "2");
    assert_eq!(part(&p, "value").unwrap()["pre"], "turn ");
    assert_eq!(part(&p, "since").unwrap()["at"], T0);
    let text = v.to_string();
    assert!(!text.contains(" of "), "a turn has no limit: {text}");
}

#[test]
fn planning_from_a_factory_that_does_not_report_the_turn() {
    let v = shown(&facts(&Ticket::Planning));
    assert_eq!(what(&v), "Drafting the plan");
    let p = parts(&v);
    assert!(part(&p, "value").is_none());
    assert!(part(&p, "since").is_none());
    assert_eq!(facts_under(&v)[2], "");
}

#[test]
fn planning_a_question_waits() {
    let history = planned();
    let f = Facts {
        history: Some(&history),
        ..facts(&Ticket::Question)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["skip", "done", "now", "todo", "todo", "todo"]);
    assert_eq!(facts_under(&v)[2], "turn 3");
    assert_eq!(v["detail"]["at"], 2);
    assert_eq!(v["detail"]["tone"], "plan");
    assert_eq!(v["detail"]["ask"], true);
    assert_eq!(what(&v), "Waiting on an answer.");
    let text = v["detail"].to_string();
    assert!(
        text.contains("The plan has one open question, in the chat below."),
        "{text}"
    );
}

#[test]
fn a_question_with_no_history_read_is_a_planning_one_by_its_labels() {
    let f = Facts {
        planning_labels: true,
        ..facts(&Ticket::Question)
    };
    assert_eq!(shown(&f)["detail"]["at"], 2);
    let v = shown(&facts(&Ticket::Question));
    assert_eq!(
        v["detail"]["at"], 3,
        "without a plan label it is production's"
    );
}

#[test]
fn production_a_step_runs() {
    let run = running();
    let history = planned();
    let f = Facts {
        run: Some(&run),
        history: Some(&history),
        ..facts(&Ticket::Running)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["skip", "done", "done", "now", "todo", "todo"]);
    assert_eq!(
        facts_under(&v),
        ["none", "", "3 turns", "step 9 of 11", "", ""]
    );
    assert_eq!(v["detail"]["at"], 3);
    assert_eq!(v["detail"]["tone"], "prod");
    assert_eq!(what(&v), "Reviewing through lenses");
    let p = parts(&v);
    let round = part(&p, "round").unwrap();
    assert_eq!(
        (round["at"].clone(), round["limit"].clone()),
        (json!(2), json!(3))
    );
    assert_eq!(round["stopped"], false);
    assert_eq!(part(&p, "since").unwrap()["at"], T0 + 3600);
    assert_eq!(v["detail"]["ticks"], json!({"at": 9, "total": 11}));
}

#[test]
fn production_without_rounds_or_a_step_count_leaves_them_out() {
    let run = Running {
        step_total: None,
        round: None,
        round_limit: None,
        step_since: None,
        ..running()
    };
    let f = Facts {
        run: Some(&run),
        ..facts(&Ticket::Running)
    };
    let v = shown(&f);
    let p = parts(&v);
    assert!(part(&p, "round").is_none(), "{p:?}");
    assert!(part(&p, "since").is_none(), "{p:?}");
    assert_eq!(
        v["detail"]["ticks"],
        Value::Null,
        "no step count, no tick row"
    );
    assert_eq!(facts_under(&v)[3], "step 9");
}

#[test]
fn a_round_without_its_limit_has_no_segments() {
    let run = Running {
        round_limit: None,
        ..running()
    };
    let f = Facts {
        run: Some(&run),
        ..facts(&Ticket::Running)
    };
    let round = part(&parts(&shown(&f)), "round").unwrap().clone();
    assert_eq!(round["at"], 2);
    assert_eq!(round["limit"], Value::Null);
}

#[test]
fn a_factory_on_an_older_tehas_shows_the_step_name_only() {
    let run = Running {
        step_number: None,
        step_total: None,
        round: None,
        round_limit: None,
        step_since: None,
        ..running()
    };
    let f = Facts {
        run: Some(&run),
        ..facts(&Ticket::Running)
    };
    let v = shown(&f);
    assert_eq!(what(&v), "Reviewing through lenses");
    assert_eq!(parts(&v).len(), 1, "{v}");
    assert_eq!(v["detail"]["ticks"], Value::Null);
    assert_eq!(facts_under(&v)[3], "");
}

#[test]
fn a_run_the_status_does_not_name_is_still_production() {
    let v = shown(&facts(&Ticket::Running));
    assert_eq!(marks(&v)[3], "now");
    assert_eq!(what(&v), "At work");
    assert_eq!(parts(&v).len(), 1);
}

#[test]
fn step_names_are_plain_words_never_tehass() {
    for (step, words) in [
        ("explore", "Reading the code"),
        ("develop", "Writing the change"),
        ("commit-pr", "Opening the pull request"),
        ("lens-review", "Reviewing through lenses"),
        ("lens-fix", "Fixing review findings"),
        ("handoff", "Handing over"),
        ("ci", "Waiting on the checks"),
    ] {
        let run = Running {
            step: Some(step.to_owned()),
            ..running()
        };
        let f = Facts {
            run: Some(&run),
            ..facts(&Ticket::Running)
        };
        let v = shown(&f);
        assert_eq!(what(&v), words);
        assert!(!v.to_string().contains(step) || step == "ci", "{v}");
    }
    let run = Running {
        step: Some("a-new-step".to_owned()),
        ..running()
    };
    let f = Facts {
        run: Some(&run),
        ..facts(&Ticket::Running)
    };
    let v = shown(&f);
    assert_eq!(what(&v), "At work");
    assert!(!v.to_string().contains("a-new-step"), "{v}");
}

#[test]
fn every_step_of_the_driver_has_words() {
    for step in [
        "explore",
        "plan",
        "branch",
        "develop",
        "adversarial",
        "commit-pr",
        "lens-review",
        "lens-fix",
        "step-back",
        "handoff",
        "ci",
        "merged",
        "review",
    ] {
        assert!(progress::doing(step).is_some(), "{step} has no words");
    }
}

#[test]
fn review_waiting_for_a_person_to_merge() {
    let pr = Pr {
        merged_by: None,
        merged_at: None,
        ..pr()
    };
    let history = vec![Cycle {
        step_total: Some(11),
        ..line(CycleKind::Work, T0, T0 + 4000)
    }];
    let f = Facts {
        pr: Some(&pr),
        history: Some(&history),
        ..facts(&Ticket::InReview)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["skip", "done", "done", "done", "wait", "todo"]);
    assert_eq!(
        facts_under(&v),
        ["none", "", "skipped", "11 steps", "waits on a person", ""]
    );
    assert_eq!(v["detail"]["at"], 4);
    assert_eq!(v["detail"]["tone"], "review");
    assert_eq!(v["detail"]["ask"], true);
    assert_eq!(what(&v), "Waiting for a person to merge");
    let p = parts(&v);
    let link = part(&p, "link").unwrap();
    assert_eq!(link["text"], "#461");
    assert_eq!(link["href"], "https://github.com/acme/acme-web/pull/461");
    assert_eq!(v["detail"]["ticks"], Value::Null, "no tick row");
    assert!(part(&p, "since").is_none(), "no time for a wait");
}

#[test]
fn stopped_in_production() {
    let mut history = planned();
    history.push(Cycle {
        step: Some("lens-fix".to_owned()),
        step_number: Some(10),
        step_total: Some(11),
        round: Some(3),
        parked: Some(true),
        ..line(CycleKind::Work, T0 + 4000, T0 + 9000)
    });
    let f = Facts {
        history: Some(&history),
        ..facts(&Ticket::NeedsPerson)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["skip", "done", "done", "stop", "todo", "todo"]);
    assert_eq!(v["stages"][3]["name"], "Production · stopped");
    assert_eq!(v["stages"][3]["fact"]["text"], "at step 10 of 11");
    assert_eq!(v["stages"][3]["fact"]["ago"], T0 + 9000);
    assert_eq!(v["detail"]["at"], 3);
    assert_eq!(v["detail"]["tone"], "stop");
    assert_eq!(what(&v), "Stopped while fixing review findings");
    let p = parts(&v);
    let round = part(&p, "round").unwrap();
    assert_eq!(round["at"], 3);
    assert_eq!(round["stopped"], true);
    assert_eq!(
        round["limit"],
        Value::Null,
        "history gives no round limit, so none is guessed"
    );
    assert!(
        v["detail"]
            .to_string()
            .contains("retry or change it from the chat"),
        "{v}"
    );
    assert_eq!(v["detail"]["ticks"], Value::Null, "no tick row");
}

#[test]
fn stopped_in_planning() {
    let history = planned();
    let f = Facts {
        history: Some(&history),
        ..facts(&Ticket::NeedsPerson)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["skip", "done", "stop", "todo", "todo", "todo"]);
    assert_eq!(v["stages"][2]["name"], "Blueprint · stopped");
    assert_eq!(v["stages"][2]["fact"]["ago"], T0 + 3660);
    assert_eq!(v["detail"]["at"], 2);
    assert_eq!(what(&v), "Stopped while planning");
}

/// A line of a kind industry does not know, after the planning turns, does
/// not move where the ticket stopped.
#[test]
fn a_line_of_an_unknown_kind_does_not_say_where_it_stopped() {
    let mut history = planned();
    history.push(line(CycleKind::Unknown, T0 + 4000, T0 + 4100));
    let f = Facts {
        history: Some(&history),
        ..facts(&Ticket::NeedsPerson)
    };
    let v = shown(&f);
    assert_eq!(v["stages"][2]["name"], "Blueprint · stopped");
    assert_eq!(what(&v), "Stopped while planning");
}

#[test]
fn stopped_with_no_history_read_says_where_it_cannot() {
    let v = shown(&facts(&Ticket::NeedsPerson));
    assert_eq!(marks(&v)[3], "stop");
    assert_eq!(what(&v), "Stopped");
    assert!(part(&parts(&v), "round").is_none());
    assert_eq!(v["stages"][3]["fact"]["text"], "");
    assert_eq!(v["stages"][3]["fact"]["ago"], Value::Null);
}

#[test]
fn shipped_with_its_times_and_tokens() {
    let mut history = planned();
    history.push(Cycle {
        step_total: Some(11),
        ..line(CycleKind::Work, T0 + 4000, T0 + 4000 + 8760)
    });
    let pr = pr();
    let f = Facts {
        shipped: true,
        pr: Some(&pr),
        history: Some(&history),
        milestone: Some("0.9 Ripeä Ilves"),
        tokens: Some(1_800_000),
        ..facts(&Ticket::Done)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["skip", "done", "done", "done", "done", "done"]);
    assert_eq!(
        facts_under(&v),
        ["none", "", "3 turns", "11 steps", "merged", ""]
    );
    assert_eq!(v["stages"][5]["fact"]["at"], T0 + 9000);
    assert_eq!(v["detail"]["at"], 5);
    assert_eq!(v["detail"]["tone"], "ship");
    assert_eq!(what(&v), "Shipped");
    let p = parts(&v);
    let link = part(&p, "link").unwrap();
    assert_eq!(link["text"], "#461");
    assert_eq!(link["post"], " by janit");
    assert!(p.iter().any(|x| x["value"] == "0.9 Ripeä Ilves"), "{p:?}");
    let took: Vec<(String, i64)> = p
        .iter()
        .filter(|x| x["kind"] == "took")
        .map(|x| {
            (
                x["pre"].as_str().unwrap().to_owned(),
                x["seconds"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        took,
        [
            ("blueprint ".to_owned(), 600 + 1200 + 660),
            ("production ".to_owned(), 8760)
        ]
    );
    assert_eq!(part(&p, "tokens").unwrap()["count"], 1_800_000);
}

#[test]
fn shipped_with_nothing_known_but_the_close() {
    let f = Facts {
        shipped: true,
        closed_at: Some(T0),
        ..facts(&Ticket::Done)
    };
    let v = shown(&f);
    assert_eq!(what(&v), "Shipped");
    assert_eq!(parts(&v).len(), 1, "{v}");
    assert_eq!(v["stages"][5]["fact"]["at"], T0);
    assert_eq!(facts_under(&v)[2], "", "planning unknown, not skipped");
}

#[test]
fn no_waiting_time_anywhere() {
    // Waits for a person or the queue: none has a time, in the box or under
    // a stage.
    let place = Place {
        at: 2,
        ahead: vec![5],
    };
    let hold = Hold {
        by: "janit".to_owned(),
        reason: "waits for the spec".to_owned(),
        waited_on: vec![],
    };
    let held = Ticket::Held(hold);
    let pr = pr();
    for now in [
        Ticket::Queued,
        held,
        Ticket::Waits(vec![7]),
        Ticket::InReview,
        Ticket::Question,
    ] {
        let f = Facts {
            place: Some(&place),
            pr: Some(&pr),
            closed_at: Some(T0),
            ..facts(&now)
        };
        let v = shown(&f);
        for p in parts(&v) {
            assert!(
                !matches!(p["kind"].as_str(), Some("since" | "ago" | "took")),
                "{now:?}: {p}"
            );
        }
        for s in v["stages"].as_array().unwrap() {
            assert!(s["fact"].get("ago").is_none(), "{now:?}: {s}");
        }
    }
}

#[test]
fn held_by_a_person_with_the_reason() {
    let hold = Hold {
        by: "janit".to_owned(),
        reason: "waits for the spec".to_owned(),
        waited_on: vec![],
    };
    let now = Ticket::Held(hold);
    let v = shown(&facts(&now));
    assert_eq!(marks(&v), ["skip", "now", "todo", "todo", "todo", "todo"]);
    assert_eq!(facts_under(&v)[1], "held");
    assert_eq!(v["detail"]["at"], 1);
    assert_eq!(what(&v), "Held by janit");
    assert!(
        parts(&v).iter().any(|p| p["text"] == "waits for the spec"),
        "{v}"
    );
}

#[test]
fn waiting_on_other_tickets_names_them() {
    let now = Ticket::Waits(vec![423, 424]);
    let f = Facts {
        epic: Some((405, 3)),
        ..facts(&now)
    };
    let v = shown(&f);
    assert_eq!(marks(&v)[1], "now");
    assert_eq!(facts_under(&v)[1], "waits");
    assert_eq!(what(&v), "Waits on other tickets");
    let issues: Vec<Value> = parts(&v)
        .into_iter()
        .filter(|p| p["kind"] == "issues")
        .map(|p| p["issues"].clone())
        .collect();
    assert_eq!(issues, [json!([423, 424]), json!([405])]);
}

#[test]
fn a_question_during_production_is_paused_in_the_review_colour() {
    let mut history = planned();
    history.push(line(CycleKind::Work, T0 + 4000, T0 + 5000));
    let f = Facts {
        history: Some(&history),
        planning_labels: true,
        ..facts(&Ticket::Question)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["skip", "done", "done", "wait", "todo", "todo"]);
    assert_eq!(v["detail"]["at"], 3);
    assert_eq!(v["detail"]["tone"], "review");
    assert_eq!(v["detail"]["ask"], true);
    assert_eq!(what(&v), "Waiting on an answer.");
}

#[test]
fn the_factory_updating_its_pull_request() {
    let run = Running {
        step: None,
        step_number: None,
        step_total: None,
        round: None,
        round_limit: None,
        step_since: None,
        ..running()
    };
    let f = Facts {
        run: Some(&run),
        ..facts(&Ticket::Refreshing)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["skip", "done", "done", "done", "now", "todo"]);
    assert_eq!(v["detail"]["at"], 4);
    assert_eq!(v["detail"]["tone"], "review");
    assert_eq!(what(&v), "The factory is updating the pull request");
    assert_eq!(part(&parts(&v), "since").unwrap()["at"], T0);
    let v = shown(&facts(&Ticket::Refreshing));
    assert!(part(&parts(&v), "since").is_none(), "no run, no time");
}

#[test]
fn retried_after_a_stop_shows_the_new_run_and_no_red() {
    let mut history = planned();
    history.push(Cycle {
        step: Some("lens-fix".to_owned()),
        parked: Some(true),
        ..line(CycleKind::Work, T0 + 4000, T0 + 9000)
    });
    let run = running();
    let f = Facts {
        run: Some(&run),
        history: Some(&history),
        ..facts(&Ticket::Running)
    };
    let v = shown(&f);
    assert!(!marks(&v).contains(&"stop".to_owned()), "{v}");
    assert_eq!(v["detail"]["tone"], "prod");
    assert_eq!(what(&v), "Reviewing through lenses");
    let queued = Facts {
        history: Some(&history),
        ..facts(&Ticket::Queued)
    };
    assert!(!marks(&shown(&queued)).contains(&"stop".to_owned()));
}

#[test]
fn closed_without_shipping_ends_where_it_reached() {
    let mut history = planned();
    history.push(line(CycleKind::Work, T0 + 4000, T0 + 5000));
    let f = Facts {
        closed_by: Some("janit"),
        history: Some(&history),
        ..facts(&Ticket::Done)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["skip", "done", "done", "end", "todo", "todo"]);
    assert_eq!(v["detail"]["at"], 3);
    assert_eq!(v["detail"]["tone"], "idle");
    assert_eq!(what(&v), "Closed without shipping");
    assert!(parts(&v).iter().any(|p| p["value"] == "janit"), "{v}");

    // Withdrawn before any work: it ends in line.
    let f = Facts {
        closed_by: Some("janit"),
        history: Some(&[]),
        ..facts(&Ticket::Done)
    };
    let v = shown(&f);
    assert_eq!(marks(&v), ["skip", "end", "todo", "todo", "todo", "todo"]);
    // Nobody named: no closer is guessed.
    let v = shown(&facts(&Ticket::Done));
    assert!(!parts(&v).iter().any(|p| p["pre"] == "closed by "), "{v}");
}

#[test]
fn a_planning_turn_line_closed_in_planning_ends_there() {
    let history = planned();
    let f = Facts {
        history: Some(&history),
        ..facts(&Ticket::Done)
    };
    assert_eq!(
        marks(&shown(&f)),
        ["skip", "done", "end", "todo", "todo", "todo"]
    );
}

#[test]
fn a_prototype_stays_done_once_the_ticket_moves_on() {
    let lab = Lab {
        url: None,
        built_at: Some(T0),
    };
    let f = Facts {
        prototype: Some(&lab),
        ..facts(&Ticket::Queued)
    };
    let v = shown(&f);
    assert_eq!(marks(&v)[0], "done");
    assert_eq!(facts_under(&v)[0], "");
}

// --- what the line is read from ---------------------------------------------

fn item(issue: u64, state: queue::State) -> queue::Item {
    queue::Item {
        issue,
        title: format!("#{issue}"),
        state,
    }
}

#[test]
fn the_place_is_the_start_order_of_what_can_start() {
    use queue::{Order, Pin, State, View};
    let view = View {
        epics: Default::default(),
        loose: [
            (1, item(1, State::CanStart)),
            (2, item(2, State::Running)),
            (3, item(3, State::CanStart)),
            (4, item(4, State::CanStart)),
            (5, item(5, State::NeedsApproval)),
        ]
        .into_iter()
        .collect(),
        releases: Default::default(),
        working: Default::default(),
        refreshing: Default::default(),
    };
    let order = Order {
        priority: vec![Pin::Issue(4)],
        epics: vec![],
        loose: vec![1, 2, 3, 4, 5],
    };
    assert_eq!(
        progress::place_of(&order, &view, 3),
        Some(Place {
            at: 3,
            ahead: vec![4, 1]
        })
    );
    assert_eq!(
        progress::place_of(&order, &view, 4),
        Some(Place {
            at: 1,
            ahead: vec![]
        })
    );
    assert_eq!(progress::place_of(&order, &view, 2), None, "it runs");
    assert_eq!(progress::place_of(&order, &view, 5), None, "not assigned");
}

#[test]
fn the_lab_is_under_the_factorys_name() {
    assert_eq!(
        progress::lab_url("https://acme-web.example.org", 398).as_deref(),
        Some("https://lab-398.acme-web.example.org/")
    );
    assert_eq!(
        progress::lab_url("http://acme-web.tehas:8080", 7).as_deref(),
        Some("http://lab-7.acme-web.tehas:8080/")
    );
    assert_eq!(progress::lab_url("acme-web", 7), None);
    assert_eq!(progress::lab_url("https://", 7), None);
}

fn issue(state: &str, labels: &[&str], prs: Value) -> Value {
    json!({
        "state": state,
        "closedAt": "2026-11-05T14:05:00Z",
        "milestone": {"title": "0.9 Ripeä Ilves"},
        "labels": {"nodes": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>()},
        "closedByPullRequestsReferences": {"nodes": prs},
        "timelineItems": {"nodes": [
            {"__typename": "LabeledEvent", "createdAt": "2026-11-04T09:00:00Z",
             "actor": {"login": "janit"}, "label": {"name": "tehas:ready"}},
            {"__typename": "ClosedEvent", "createdAt": "2026-11-05T13:00:00Z", "actor": {"login": "first"}},
            {"__typename": "ClosedEvent", "createdAt": "2026-11-05T14:05:00Z", "actor": {"login": "teammate"}}
        ]},
    })
}

#[test]
fn the_pull_request_is_the_merged_one_else_the_open_one() {
    use workshop_sync::ticket_chat;
    let prs = json!([
        {"number": 460, "url": "https://github.com/acme/acme-web/pull/460", "state": "CLOSED", "mergedAt": null},
        {"number": 461, "url": "https://github.com/acme/acme-web/pull/461", "state": "MERGED",
         "mergedAt": "2026-11-05T14:05:00Z", "mergedBy": {"login": "janit"}},
        {"number": 462, "url": "https://github.com/acme/acme-web/pull/462", "state": "OPEN", "mergedAt": null}
    ]);
    let i = issue("CLOSED", &[], prs);
    let pr = ticket_chat::pull_request(&i).unwrap();
    assert_eq!(pr.number, 461);
    assert_eq!(pr.merged_by.as_deref(), Some("janit"));
    assert_eq!(pr.merged_at, ticket_chat::closed_at(&i));
    assert!(ticket_chat::shipped(&i, Some(&pr)));
    assert_eq!(ticket_chat::closed_by(&i).as_deref(), Some("teammate"));
    assert_eq!(
        ticket_chat::milestone(&i).as_deref(),
        Some("0.9 Ripeä Ilves")
    );

    let open = issue(
        "OPEN",
        &["tehas:awaiting-merge"],
        json!([{"number": 462, "url": "https://github.com/acme/acme-web/pull/462", "state": "OPEN", "mergedAt": null}]),
    );
    let pr = ticket_chat::pull_request(&open).unwrap();
    assert_eq!((pr.number, pr.merged_by, pr.merged_at), (462, None, None));
    assert_eq!(
        ticket_chat::closed_by(&open),
        None,
        "an open issue was closed by nobody now"
    );

    let none = issue(
        "CLOSED",
        &[],
        json!([
            {"number": 460, "url": "https://github.com/acme/acme-web/pull/460", "state": "CLOSED", "mergedAt": null}
        ]),
    );
    assert_eq!(ticket_chat::pull_request(&none), None);
    assert!(!ticket_chat::shipped(&none, None));
    assert!(ticket_chat::shipped(
        &issue("CLOSED", &["tehas:shipped"], json!([])),
        None
    ));
}

#[test]
fn a_plan_label_is_a_planning_flow() {
    use workshop_sync::ticket_chat;
    assert!(ticket_chat::planning_labels(&issue(
        "OPEN",
        &["tehas:plan"],
        json!([])
    )));
    assert!(ticket_chat::planning_labels(&issue(
        "OPEN",
        &["tehas:refine", "tehas:question"],
        json!([])
    )));
    assert!(!ticket_chat::planning_labels(&issue(
        "OPEN",
        &["tehas:ready", "tehas:question"],
        json!([])
    )));
}

#[test]
fn a_pull_request_from_the_history_is_one_on_github_only() {
    let pr = progress::pr_of_url("https://github.com/acme/widget/pull/9").unwrap();
    assert_eq!(
        (pr.number, pr.url.as_str()),
        (9, "https://github.com/acme/widget/pull/9")
    );
    for bad in [
        "https://github.com/acme/widget/issues/9",
        "https://github.com/acme/widget/pull/09",
        "https://github.com/acme/widget/pull/9/files",
        "https://example.org/acme/widget/pull/9",
        "http://github.com/acme/widget/pull/9",
        "https://github.com/acme/wid get/pull/9",
        "https://github.com/acme/widget/pull/",
    ] {
        assert_eq!(progress::pr_of_url(bad), None, "{bad}");
    }
}
