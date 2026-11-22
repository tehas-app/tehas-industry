//! The ticket chat as a terminal sees it (spec
//! `docs/specs/2026-11-11-terminal-chat.md`): the page's view made into
//! rows and choices, and what a pick does.

use serde_json::{Value, json};
use workshop::terminal::{Pick, SAVE_EDIT, pick, view};

fn page(chat: Value) -> Value {
    json!({
        "issue": 7,
        "title": "A ticket",
        "url": "https://github.com/acme/web/issues/7",
        "you": "janit",
        "state": {"says": "Ready", "tone": "ok"},
        "question": null,
        "assistant": {"on": true, "thinking": false},
        "chat": chat,
    })
}

#[test]
fn rows_say_who_wrote_them_and_keep_their_key() {
    let v = view(&page(json!([
        {"id": 1, "at": 10, "kind": "say", "who": "janit", "text": "Hi"},
        {"id": 2, "at": 11, "kind": "assistant", "text": "Hello"},
        {"at": 12, "kind": "line", "text": "Marked ready by teammate"},
        {"id": 3, "at": 13, "kind": "propose", "press": {"kind": "start"}, "text": "Start it", "enabled": true, "why": null},
    ])));
    let rows = v["rows"].as_array().unwrap();
    let who: Vec<&str> = rows.iter().map(|r| r["who"].as_str().unwrap()).collect();
    assert_eq!(who, ["you", "assistant", "note", "assistant"]);
    assert_eq!(rows[3]["text"], "Proposed: Start it");
    assert_eq!(rows[0]["key"], "c1");
    let line = rows[2]["key"].as_str().unwrap();
    assert!(line.starts_with("l12-"), "{line}");
    // The same line has the same key on the next read.
    let again = view(&page(
        json!([{"at": 12, "kind": "line", "text": "Marked ready by teammate"}]),
    ));
    assert_eq!(again["rows"][0]["key"], line);
    assert_eq!(v["state"], "Ready");
    assert_eq!(v["busy"], false);
}

#[test]
fn choices_are_what_came_up_since_the_person_last_wrote() {
    let v = view(&page(json!([
        {"id": 1, "at": 10, "kind": "propose", "press": {"kind": "start"}, "text": "Old", "enabled": true, "why": null},
        {"id": 2, "at": 11, "kind": "say", "who": "janit", "text": "And now?"},
        {"id": 3, "at": 12, "kind": "propose", "press": {"kind": "plan"}, "text": "Plan it", "enabled": true, "why": null},
        {"id": 4, "at": 12, "kind": "propose", "press": {"kind": "retry"}, "text": "Retry", "enabled": false, "why": "Not now."},
    ])));
    assert_eq!(
        v["choices"],
        json!([
            {"id": "p3", "label": "Plan it", "enabled": true, "why": null},
            {"id": "p4", "label": "Retry", "enabled": false, "why": "Not now."},
        ])
    );
}

#[test]
fn a_question_offers_its_answers() {
    let mut p = page(json!([]));
    p["question"] = json!({"answers": [
        {"label": "Adopt all", "choice": "option:1"},
        {"label": "End this planning session", "choice": "end"},
    ], "why": null});
    let v = view(&p);
    assert_eq!(
        v["choices"][1],
        json!({"id": "a1", "label": "End this planning session", "enabled": true, "why": null})
    );
    // The pick is the answer press of the choice's word, as the person.
    assert_eq!(
        pick(&p, "a1"),
        Ok(Pick::Act(
            json!({"issue": 7, "choice": "end", "by": "janit"})
        ))
    );
    p["question"]["why"] = json!("Your account is not one this factory takes work from.");
    assert_eq!(
        pick(&p, "a0").unwrap_err(),
        "Your account is not one this factory takes work from."
    );
}

#[test]
fn a_stop_offers_its_answers() {
    let mut p = page(json!([]));
    p["stop"] = json!({"answers": [
        {"label": "Retry with the issue and all its comments", "choice": "retry"},
        {"label": "Leave it parked", "choice": "park"},
    ], "why": null});
    let v = view(&p);
    assert_eq!(v["choices"][1]["label"], "Leave it parked");
    assert_eq!(
        pick(&p, "a1"),
        Ok(Pick::Act(
            json!({"issue": 7, "choice": "park", "by": "janit"})
        ))
    );
    assert!(pick(&p, "a2").is_err());
}

#[test]
fn a_pick_is_the_press_of_the_view_never_one_sent() {
    let p = page(json!([
        {"id": 5, "at": 1, "kind": "propose", "press": {"kind": "hold", "reason": "Design"}, "text": "Hold it", "enabled": true, "why": null},
        {"id": 6, "at": 1, "kind": "propose", "press": {"kind": "retry"}, "text": "Retry", "enabled": false, "why": "Not now."},
    ]));
    assert_eq!(
        pick(&p, "p5"),
        Ok(Pick::Act(json!({"kind": "hold", "reason": "Design"})))
    );
    assert_eq!(pick(&p, "p6").unwrap_err(), "Not now.");
    assert!(pick(&p, "p7").is_err());
    assert!(pick(&p, "x5").is_err());
    assert!(pick(&p, "").is_err());
}

#[test]
fn a_change_plugin_skills_shaped_names_them_as_the_card_does() {
    let p = page(json!([
        {"id": 8, "at": 1, "kind": "edit", "text": "A new title and text", "title": "New", "body": "Text", "saved": false, "shaped_with": ["Spec interview"]},
        {"id": 9, "at": 2, "kind": "edit", "text": "A new title and text", "title": "Other", "body": "More", "saved": false},
    ]));
    let v = view(&p);
    let text = |i: usize| v["rows"][i]["text"].as_str().unwrap().to_owned();
    assert!(
        text(0).starts_with(
            "Proposed a new title and text · Shaped with Spec interview:\n\nNew\n\nText"
        ),
        "{}",
        text(0)
    );
    assert!(
        text(1).starts_with("Proposed a new title and text:\n\nOther"),
        "{}",
        text(1)
    );
}

#[test]
fn a_proposed_change_is_saved_only_where_it_may_be() {
    let mut p = page(json!([
        {"id": 8, "at": 1, "kind": "edit", "text": "A new title and text", "title": "New", "body": "Text", "saved": false},
    ]));
    let v = view(&p);
    assert_eq!(v["choices"][0]["label"], SAVE_EDIT);
    assert_eq!(v["choices"][0]["enabled"], false);
    assert!(
        v["rows"][0]["text"]
            .as_str()
            .unwrap()
            .contains("New\n\nText")
    );
    p["walk"] = json!({"may_withdraw": false, "may_change": true});
    assert_eq!(pick(&p, "e8"), Ok(Pick::Change(8)));
    p["chat"][0]["saved"] = json!(true);
    assert_eq!(view(&p)["choices"], json!([]));
}
