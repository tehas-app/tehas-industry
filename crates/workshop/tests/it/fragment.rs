//! Obeya's bridge fragment, read and merged into the bridge answer
//! (`workshop::fragment`): fail closed, within tehas's limits.

use serde_json::{Value, json};
use workshop::fragment::{self, Kept, MAX_AGE, NOTE_LINK, NOTE_TEXTS};
use workshop::web::bridge_answer;

use crate::support::FACTORY;

const OBEYA: &str = "http://obeya.example.org";
/// 2026-11-18T12:00:00Z.
const NOW: i64 = 1_795_003_200;
const TIME: &str = "2026-11-18T12:00:00Z";
const Q: &str = NOTE_TEXTS[0];

fn good() -> Value {
    json!({
        "fragment": 1,
        "factory": FACTORY,
        "time": TIME,
        "menu": [{"id": "obeya", "label": "Obeya", "url": format!("{OBEYA}/f/{FACTORY}/"), "open": "page"}],
        "ticketNotes": [
            {"issue": 42, "text": "A question waits for an answer"},
            {"issue": 57, "text": "Stopped, waiting for a person", "link": "https://elsewhere.example/57"}
        ]
    })
}

fn kept(fragment: Value) -> Kept {
    Kept { at: NOW, fragment }
}

/// Industry's answer with the wizard and the Releases view in the menu.
fn answer() -> Value {
    bridge_answer(
        true,
        Some("http://wizard.example.org/f/acme-web"),
        Some("http://industry.example.org/factory/acme-web/releases"),
        NOW,
    )
}

fn merged(fragment: Value) -> Value {
    fragment::merge(answer(), Some(&kept(fragment)), OBEYA, FACTORY, NOW)
}

fn ids(v: &Value) -> Vec<&str> {
    v["menu"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| m["id"].as_str().unwrap())
        .collect()
}

#[test]
fn a_good_fragment_is_read_and_anything_else_is_not() {
    let body = serde_json::to_vec(&good()).unwrap();
    assert_eq!(fragment::read(&body, FACTORY, NOW), Some(kept(good())));
    // Its clock may be a little off either way.
    assert!(fragment::read(&body, FACTORY, NOW + MAX_AGE).is_some());
    assert!(fragment::read(&body, FACTORY, NOW - MAX_AGE).is_some());
    let broken = |k: &str, v: Value| {
        let mut f = good();
        f[k] = v;
        serde_json::to_vec(&f).unwrap()
    };
    for (why, body) in [
        ("not JSON", b"<html>".to_vec()),
        ("not an object", b"[1]".to_vec()),
        ("another version", broken("fragment", json!(2))),
        ("no version", broken("fragment", Value::Null)),
        ("another factory", broken("factory", json!("acme-api"))),
        ("no time", broken("time", Value::Null)),
        ("a time that is not one", broken("time", json!("noon"))),
        ("too old", broken("time", json!("2026-11-18T11:57:59Z"))),
        ("ahead", broken("time", json!("2026-11-18T12:02:01Z"))),
        (
            "too big",
            broken("pad", json!("x".repeat(fragment::BODY_MAX))),
        ),
    ] {
        assert_eq!(fragment::read(&body, FACTORY, NOW), None, "{why}");
    }
    assert_eq!(
        fragment::read(&serde_json::to_vec(&good()).unwrap(), "acme-api", NOW),
        None
    );
}

#[test]
fn the_item_goes_after_industrys_and_the_notes_link_through_the_workshop() {
    let v = merged(good());
    assert_eq!(ids(&v), ["ticket", "releases", "obeya"], "{v}");
    // tehas 1.0's bridge takes `open`, so Obeya's is passed on.
    assert_eq!(
        v["menu"][2],
        json!({"id": "obeya", "label": "Obeya",
               "url": "http://obeya.example.org/f/acme-web/", "open": "page"})
    );
    assert_eq!(
        v["ticketNotes"],
        json!([
            {"issue": 42, "text": "A question waits for an answer", "link": "/host/obeya/ticket/42"},
            {"issue": 57, "text": "Stopped, waiting for a person", "link": "/host/obeya/ticket/57"}
        ])
    );
    assert_eq!(NOTE_LINK, "/host/obeya/ticket/");
    // Industry's own fields are as they were.
    for k in ["bridge", "host", "time", "ticketLink"] {
        assert_eq!(v[k], answer()[k], "{k}");
    }
    // Industry gave no menu: Obeya's item is the menu.
    let bare = bridge_answer(false, None, None, NOW);
    let v = fragment::merge(bare, Some(&kept(good())), OBEYA, FACTORY, NOW);
    assert_eq!(ids(&v), ["obeya"], "{v}");
}

const VENDORED: &str = include_str!("../../../../vendor/tehas/api/host-bridge.schema.json");

#[test]
fn the_vendored_tehas_takes_dock_and_page() {
    assert_eq!(fragment::opens(VENDORED), ["dock", "page"]);
    assert!(fragment::opens("not json").is_empty());
    assert!(fragment::opens("{}").is_empty());
}

#[test]
fn an_open_tehas_knows_is_kept_and_any_other_is_left_out() {
    let opens = fragment::opens(VENDORED);
    let at = |open: Value, opens: &[String]| {
        let mut f = good();
        f["menu"][0]["open"] = open;
        fragment::merge_as(answer(), Some(&kept(f)), OBEYA, FACTORY, NOW, opens)["menu"][2].clone()
    };
    assert_eq!(at(json!("dock"), &opens)["open"], "dock");
    // An `open` tehas does not know, or none: the item without it.
    for odd in [json!("window"), json!(1), Value::Null] {
        let item = at(odd.clone(), &opens);
        assert_eq!(item["id"], "obeya", "{odd}");
        assert!(item.get("open").is_none(), "{odd}: {item}");
    }
    // A tehas whose bridge has no `open`: the item without it.
    let item = at(json!("page"), &[]);
    assert_eq!(item["id"], "obeya", "{item}");
    assert!(item.get("open").is_none(), "{item}");
    // `merge` is the merge against the vendored contract.
    assert_eq!(
        merged(good()),
        fragment::merge_as(answer(), Some(&kept(good())), OBEYA, FACTORY, NOW, &opens)
    );
}

#[test]
fn no_fragment_an_old_one_or_another_factorys_leaves_the_answer_as_it_is() {
    let a = answer();
    let same = |kept: Option<&Kept>, now: i64| {
        let v = fragment::merge(a.clone(), kept, OBEYA, FACTORY, now);
        assert_eq!(v, a, "{kept:?} at {now}");
    };
    same(None, NOW);
    let k = kept(good());
    same(Some(&k), NOW + MAX_AGE + 1);
    // Kept at a time ahead of the clock: not trusted.
    same(Some(&k), NOW - 1);
    let mut other = good();
    other["factory"] = json!("acme-api");
    same(Some(&kept(other)), NOW);
    let mut version = good();
    version["fragment"] = json!(2);
    same(Some(&kept(version)), NOW);
    for junk in [json!(null), json!([]), json!("x"), json!({})] {
        same(Some(&kept(junk)), NOW);
    }
    // Still fresh at the edge.
    assert_ne!(
        fragment::merge(a.clone(), Some(&k), OBEYA, FACTORY, NOW + MAX_AGE),
        a
    );
}

#[test]
fn each_broken_item_is_left_out_alone() {
    let item = |k: &str, v: Value| {
        let mut f = good();
        f["menu"][0][k] = v;
        f
    };
    for (why, f) in [
        ("another id", item("id", json!("ticket"))),
        ("the releases id", item("id", json!("releases"))),
        ("no label", item("label", Value::Null)),
        ("an empty label", item("label", json!(""))),
        ("a long label", item("label", json!("x".repeat(25)))),
        ("two lines", item("label", json!("Obe\nya"))),
        ("padded", item("label", json!(" Obeya"))),
        ("another label", item("label", json!("Obeya for alice"))),
        ("no url", item("url", Value::Null)),
        (
            "another origin",
            item("url", json!("http://elsewhere.example/f/acme-web/")),
        ),
        (
            "a longer host",
            item("url", json!("http://obeya.example.org.evil/f/acme-web/")),
        ),
        (
            "a user in it",
            item("url", json!("http://obeya.example.org@evil/f/acme-web/")),
        ),
        (
            "another factory",
            item("url", json!("http://obeya.example.org/f/acme-api/")),
        ),
        (
            "a factory whose name starts the same",
            item("url", json!("http://obeya.example.org/f/acme-web-2/")),
        ),
        (
            "not under /f/",
            item("url", json!("http://obeya.example.org/acme-web/")),
        ),
        (
            "a space",
            item("url", json!("http://obeya.example.org/f/acme-web/ x")),
        ),
        (
            "too long",
            item(
                "url",
                json!(format!(
                    "http://obeya.example.org/f/acme-web/{}",
                    "x".repeat(500)
                )),
            ),
        ),
    ] {
        let v = merged(f);
        assert_eq!(ids(&v), ["ticket", "releases"], "{why}: {v}");
        assert_eq!(v["ticketNotes"].as_array().unwrap().len(), 2, "{why}: {v}");
    }
    // Only the factory's own address: never a chat's, a view's or a
    // ticket's, since the bridge is public.
    for url in [
        "http://obeya.example.org/f/acme-web",
        "http://obeya.example.org/f/acme-web/c/a1",
        "http://obeya.example.org/f/acme-web/t/42",
        "http://obeya.example.org/f/acme-web/?view=milestones",
        "http://obeya.example.org/f/acme-web/#m-3",
    ] {
        assert_eq!(
            ids(&merged(item("url", json!(url)))),
            ["ticket", "releases"],
            "{url}"
        );
    }
    // A second item, or one after a broken one, is not taken.
    let mut f = good();
    f["menu"] = json!([
        {"id": "obeya", "label": "", "url": format!("{OBEYA}/f/{FACTORY}/")},
        {"id": "obeya", "label": "Obeya", "url": format!("{OBEYA}/f/{FACTORY}/")},
        {"id": "more", "label": "More", "url": format!("{OBEYA}/f/{FACTORY}/")}
    ]);
    assert_eq!(ids(&merged(f)), ["ticket", "releases", "obeya"]);
}

#[test]
fn four_items_are_the_most_and_obeya_takes_no_ones_place() {
    let mut a = answer();
    a["menu"].as_array_mut().unwrap().extend([
        json!({"id": "a", "label": "A", "url": "http://a.example/"}),
        json!({"id": "b", "label": "B", "url": "http://b.example/"}),
    ]);
    let v = fragment::merge(a.clone(), Some(&kept(good())), OBEYA, FACTORY, NOW);
    assert_eq!(ids(&v), ["ticket", "releases", "a", "b"], "{v}");
    // The notes still go.
    assert_eq!(v["ticketNotes"].as_array().unwrap().len(), 2);
    a["menu"].as_array_mut().unwrap().truncate(2);
    a["menu"][1]["id"] = json!("obeya");
    let v = fragment::merge(a, Some(&kept(good())), OBEYA, FACTORY, NOW);
    assert_eq!(ids(&v), ["ticket", "obeya"], "{v}");
    assert_eq!(
        v["menu"][1]["url"],
        "http://industry.example.org/factory/acme-web/releases"
    );
}

#[test]
fn each_broken_note_is_left_out_alone() {
    let note = |n: Value| {
        let mut f = good();
        f["ticketNotes"] = json!([n, {"issue": 7, "text": Q}]);
        merged(f)["ticketNotes"].clone()
    };
    let kept_one = json!([{"issue": 7, "text": Q, "link": "/host/obeya/ticket/7"}]);
    for (why, n) in [
        ("no issue", json!({"text": Q})),
        ("issue 0", json!({"issue": 0, "text": Q})),
        (
            "issue too big",
            json!({"issue": 1_000_000_000_u64, "text": Q}),
        ),
        ("issue negative", json!({"issue": -1, "text": Q})),
        ("issue a fraction", json!({"issue": 4.5, "text": Q})),
        ("issue as text", json!({"issue": "42", "text": Q})),
        ("no text", json!({"issue": 42})),
        ("empty text", json!({"issue": 42, "text": ""})),
        ("blank text", json!({"issue": 42, "text": " \n "})),
        // Free text, however short and plain, could carry what a person
        // said: the bridge is public, so only the spec's notes go.
        (
            "free text",
            json!({"issue": 42, "text": "alice asked about this"}),
        ),
        ("a login", json!({"issue": 42, "text": "alice"})),
        ("padded", json!({"issue": 42, "text": format!(" {Q}")})),
        (
            "another case",
            json!({"issue": 42, "text": Q.to_uppercase()}),
        ),
        ("not an object", json!(Q)),
    ] {
        assert_eq!(note(n), kept_one, "{why}");
    }
    for text in NOTE_TEXTS {
        assert_eq!(note(json!({"issue": 42, "text": text}))[0]["text"], text);
        assert!((1..=60).contains(&text.chars().count()), "{text}");
    }
}

/// The largest issue a note may name is 999999999, the bound tehas's bridge
/// takes, in the merged answer and in the typed form alike.
#[test]
fn a_note_on_the_last_issue_number_is_kept_and_one_past_it_is_not() {
    for (issue, keep) in [(999_999_999_u64, true), (1_000_000_000, false)] {
        let mut f = good();
        f["ticketNotes"] = json!([{"issue": issue, "text": Q}]);
        let notes = merged(f.clone())["ticketNotes"].clone();
        let typed = kept(f).typed(OBEYA, FACTORY).unwrap().notes;
        if keep {
            assert_eq!(
                notes,
                json!([{"issue": issue, "text": Q, "link": format!("{NOTE_LINK}{issue}")}])
            );
            assert_eq!(
                typed,
                [fragment::Note {
                    issue,
                    text: fragment::NoteText::Question
                }]
            );
        } else {
            assert_eq!(notes, Value::Null, "{issue}");
            assert!(typed.is_empty(), "{issue}");
        }
    }
}

#[test]
fn three_notes_a_ticket_and_two_hundred_in_all() {
    let mut a = answer();
    a["ticketNotes"] = json!([{"issue": 42, "text": "Industry's own"}]);
    let mut f = good();
    f["ticketNotes"] = json!(
        (0..5)
            .map(|i| json!({"issue": 42, "text": NOTE_TEXTS[i % 2]}))
            .collect::<Vec<_>>()
    );
    let v = fragment::merge(a, Some(&kept(f)), OBEYA, FACTORY, NOW);
    let texts: Vec<&str> = v["ticketNotes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts,
        ["Industry's own", NOTE_TEXTS[0], NOTE_TEXTS[1]],
        "{v}"
    );
    // Industry's own note keeps its own link, here none.
    assert!(v["ticketNotes"][0].get("link").is_none());
    let mut f = good();
    f["ticketNotes"] = json!(
        (1..=300)
            .map(|i| json!({"issue": i, "text": Q}))
            .collect::<Vec<_>>()
    );
    let v = merged(f);
    let notes = v["ticketNotes"].as_array().unwrap();
    assert_eq!(notes.len(), 200);
    assert_eq!(notes[199]["issue"], 200);
    // No notes from Obeya: none are added, not even an empty list.
    let mut f = good();
    f["ticketNotes"] = json!([]);
    assert!(merged(f).get("ticketNotes").is_none());
}

/// The typed form (`Kept::typed`, IND-G4a, tehas-obeya#329) answers what
/// the loose reads pull off the fragment, on the sample bytes tehas-obeya
/// parses: `merge` answers exactly the bytes the typed form describes.
#[test]
fn the_typed_form_answers_the_sample_as_the_loose_reads_do() {
    let obeya = "http://obeya.tehas";
    let body =
        std::fs::read(std::path::Path::new(crate::samples::DIR).join("fragment.json")).unwrap();
    let k = fragment::read(&body, FACTORY, NOW).expect("the sample reads");
    let t = k.typed(obeya, FACTORY).expect("typed");
    assert_eq!(t.factory, FACTORY);
    assert_eq!(
        t.menu,
        Some(fragment::MenuItem {
            open: Some("page".into())
        })
    );
    assert_eq!(
        t.notes,
        [
            fragment::Note {
                issue: 418,
                text: fragment::NoteText::Question,
            },
            fragment::Note {
                issue: 431,
                text: fragment::NoteText::Stopped,
            },
        ]
    );
    // What merge answers the dashboard is what the typed form says: the
    // item, and the notes with their links.
    let open = t.menu.as_ref().unwrap().open.clone().unwrap();
    assert_eq!(
        t.notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(),
        [NOTE_TEXTS[0], NOTE_TEXTS[1]]
    );
    let empty = bridge_answer(false, None, None, NOW);
    let v = fragment::merge(empty, Some(&k), obeya, FACTORY, NOW);
    assert_eq!(
        v["menu"],
        json!([{"id": fragment::ITEM, "label": fragment::LABEL,
                "url": format!("{obeya}/f/{FACTORY}/"), "open": open}])
    );
    let rebuilt: Vec<Value> = t
        .notes
        .iter()
        .map(|n| {
            json!({"issue": n.issue, "text": n.text.as_str(),
                   "link": format!("{NOTE_LINK}{}", n.issue)})
        })
        .collect();
    assert_eq!(v["ticketNotes"], json!(rebuilt));
}

#[test]
fn a_broken_fragment_is_refused_typed_as_the_loose_read_refuses_it() {
    let bare = bridge_answer(false, None, None, NOW);
    // Not of this version, not for this factory, not an object: the typed
    // form answers nothing, and merge leaves the answer as it is.
    let mut no_version = good();
    no_version["fragment"] = json!(2);
    let mut other = good();
    other["factory"] = json!("acme-api");
    for f in [json!(null), json!("x"), no_version, other] {
        let k = kept(f);
        assert_eq!(k.typed(OBEYA, FACTORY), None);
        assert_eq!(
            fragment::merge(bare.clone(), Some(&k), OBEYA, FACTORY, NOW),
            bare
        );
    }
    // A broken element is dropped alone on both sides: an item of another
    // id is passed by, an `open` tehas does not know is left out, and a
    // note of free text or of issue 0 goes, leaving the bytes as if the
    // fragment had carried only the elements the typed form answers.
    let mut f = good();
    f["menu"] = json!([
        {"id": "ticket", "label": "Tickets", "url": format!("{OBEYA}/f/{FACTORY}/")},
        {"id": fragment::ITEM, "label": fragment::LABEL,
         "url": format!("{OBEYA}/f/{FACTORY}/"), "open": "window"},
    ]);
    f["ticketNotes"] = json!([
        {"issue": 0, "text": NOTE_TEXTS[0]},
        {"issue": 42, "text": "alice asked about this"},
        {"issue": 43, "text": NOTE_TEXTS[1]},
    ]);
    let k = kept(f);
    let t = k.typed(OBEYA, FACTORY).expect("typed");
    assert_eq!(t.menu, Some(fragment::MenuItem { open: None }));
    assert_eq!(
        t.notes,
        [fragment::Note {
            issue: 43,
            text: fragment::NoteText::Stopped
        }]
    );
    let v = fragment::merge(bare, Some(&k), OBEYA, FACTORY, NOW);
    assert_eq!(v["menu"][0]["id"], fragment::ITEM);
    assert!(v["menu"][0].get("open").is_none(), "{}", v["menu"][0]);
    assert_eq!(
        v["ticketNotes"],
        json!([{"issue": 43, "text": NOTE_TEXTS[1], "link": format!("{NOTE_LINK}43")}])
    );
}

/// The fragment industry takes whole, as a sample tehas-obeya builds its
/// own against (see `samples`): Obeya at `http://obeya.tehas`, a note of
/// each text, and every element of it reaches the bridge.
#[test]
fn the_sample_fragment_is_taken_whole() {
    let obeya = "http://obeya.tehas";
    let fragment = json!({
        "fragment": fragment::VERSION,
        "factory": FACTORY,
        "time": TIME,
        "menu": [{"id": fragment::ITEM, "label": fragment::LABEL,
                  "url": format!("{obeya}/f/{FACTORY}/"), "open": "page"}],
        "ticketNotes": [
            {"issue": 418, "text": NOTE_TEXTS[0]},
            {"issue": 431, "text": NOTE_TEXTS[1]},
        ],
    });
    let body = serde_json::to_vec(&fragment).unwrap();
    let k = fragment::read(&body, FACTORY, NOW).expect("read");
    let empty = bridge_answer(false, None, None, NOW);
    let merged = fragment::merge(empty, Some(&k), obeya, FACTORY, NOW);
    assert_eq!(merged["menu"].as_array().map(Vec::len), Some(1));
    assert_eq!(merged["menu"][0]["url"], fragment["menu"][0]["url"]);
    let notes: Vec<(u64, &str)> = merged["ticketNotes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| (n["issue"].as_u64().unwrap(), n["text"].as_str().unwrap()))
        .collect();
    assert_eq!(notes, [(418, NOTE_TEXTS[0]), (431, NOTE_TEXTS[1])]);
    crate::samples::check("fragment.json", fragment);
}

/// The bridge fragment's sample stays as it is until Obeya's room is
/// framed (#2528): the shell framing an annex's plugin views takes no
/// menu item from the legacy dashboard's bridge, so the sample keeps its
/// bytes and its menu item still reaches the bridge's answer.
#[test]
fn the_bridge_fragment_sample_keeps_its_menu_item_until_the_room_is_framed() {
    use sha2::Digest;
    let body =
        std::fs::read(std::path::Path::new(crate::samples::DIR).join("fragment.json")).unwrap();
    let hash: String = sha2::Sha256::digest(&body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        hash,
        "9680357281353637157b853f8e7b7bffec674bf2cfb0df3cfdc04cc9ae30cd50"
    );
    let obeya = "http://obeya.tehas";
    let k = fragment::read(&body, FACTORY, NOW).expect("the sample reads");
    let merged = fragment::merge(
        bridge_answer(false, None, None, NOW),
        Some(&k),
        obeya,
        FACTORY,
        NOW,
    );
    assert_eq!(merged["menu"].as_array().map(Vec::len), Some(1), "{merged}");
    assert_eq!(merged["menu"][0]["url"], "http://obeya.tehas/f/acme-web/");
}
