//! The renderer: a surface the reader holds becomes a drawing of words,
//! links and presses only. The room answer of the UI layer spec §7.2 is
//! the fixture; the rules are those of the module: words resolve from the
//! data model and an element whose word is not there drops on its own, a
//! surface without its root card fails to plain, an act becomes a press
//! that travels the page's own route, an open becomes a link, a local
//! call runs only when it formats, and the contract declares the room's
//! minimal core: the live stream, the presses and the attachments.

use std::path::Path;

use a2ui::{Catalog, Drawing, Element, Message, Reader, Row, Target, render};

fn chat() -> Catalog {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("api")
        .join("chat-catalog.schema.json");
    Catalog::parse(&std::fs::read_to_string(path).expect("the chat catalog is there"))
        .expect("it parses")
}

/// The surface of `messages`, rendered at `now` with the person's minute
/// offset. The messages all speak of surface "s".
fn drawn(messages: &[String], now: i64) -> Drawing {
    let catalog = chat();
    let mut reader = Reader::new(catalog.clone());
    for text in messages {
        reader
            .apply(&Message::parse(text).expect("the fixture parses"))
            .expect("the fixture applies");
    }
    let surface = reader.surface("s").expect("the surface is held");
    render(&catalog, surface, now, 0)
}

fn answer(messages: &[String], now: i64) -> (Option<String>, Vec<Element>) {
    match drawn(messages, now) {
        Drawing::Card(card) => (card.text, card.children),
        Drawing::Plain { text } => panic!("the room answer drew plain: {text}"),
    }
}

const CREATE: &str = r#"{"version":"1.0","createSurface":{"surfaceId":"s"}}"#;

fn components(parts: &str) -> String {
    format!(r#"{{"version":"1.0","updateComponents":{{"surfaceId":"s","components":[{parts}]}}}}"#)
}

fn model(path: &str, value: &str) -> String {
    format!(
        r#"{{"version":"1.0","updateDataModel":{{"surfaceId":"s","path":"{path}","value":{value}}}}}"#
    )
}

/// The room answer of §7.2: the words, one act with its reason, one open
/// and three replies.
fn room() -> Vec<String> {
    vec![
        CREATE.to_string(),
        components(
            r#"{"id":"root","component":"Card","text":{"@path":"/answer"},
                "children":["hold","pr","r1","r2","r3"]},
               {"id":"hold","component":"Act","label":"Hold","note":{"@path":"/reason"},
                "action":{"event":{"name":"hold","context":{"reason":{"@path":"/reason"}}}}},
               {"id":"pr","component":"Open","target":"pullRequest","label":"Open the pull request"},
               {"id":"r1","component":"Reply","label":{"@path":"/reply-1"}},
               {"id":"r2","component":"Reply","label":{"@path":"/reply-2"}},
               {"id":"r3","component":"Reply","label":"Something else"}"#,
        ),
        model("/answer", r#""The pull request is open and green.""#),
        model("/reason", r#""The night build has not finished.""#),
        model("/reply-1", r#""Merge it""#),
        model("/reply-2", r#""Hold it for tonight""#),
    ]
}

#[test]
fn the_room_answer_draws_words_links_and_presses() {
    let (text, children) = answer(&room(), 1_764_662_400);
    assert_eq!(text.as_deref(), Some("The pull request is open and green."));
    assert_eq!(children.len(), 5, "{children:?}");
    let Element::Act {
        label,
        notes,
        press,
        ..
    } = &children[0]
    else {
        panic!("the first child is the hold act: {:?}", children[0])
    };
    assert_eq!(label, "Hold");
    assert_eq!(notes.join("|"), "The night build has not finished.");
    assert_eq!(press.name, "hold");
    assert_eq!(press.surface_id, "s");
    assert_eq!(press.component_id, "hold");
    assert_eq!(
        press.context.get("reason").and_then(a2ui::Json::as_str),
        Some("The night build has not finished.")
    );
    let Element::Open {
        target,
        label,
        issue,
        ..
    } = &children[1]
    else {
        panic!("the second child is the open: {:?}", children[1])
    };
    assert_eq!(*target, Target::PullRequest);
    assert_eq!(label, "Open the pull request");
    assert_eq!(*issue, None);
    for child in &children[2..] {
        match child {
            Element::Reply { .. } | Element::Act { .. } => {}
            other => panic!("a reply set holds chips: {other:?}"),
        }
    }
    let Element::Reply { label, .. } = &children[4] else {
        panic!("the last chip: {:?}", children[4])
    };
    assert_eq!(label, "Something else");
}

#[test]
fn a_press_context_resolves_its_bindings_wherever_they_stand() {
    let messages = vec![
        CREATE.to_string(),
        components(
            r#"{"id":"root","component":"Card","children":["move"],
                "text":"the plan"},
               {"id":"move","component":"Act","label":"Move to 0.9",
                "action":{"event":{"name":"move","context":{
                    "release":{"@path":"/release"},
                    "flags":["a",{"@path":"/flag"}]}}}}"#,
        ),
        model("/release", r#""0.9""#),
        model("/flag", r#""green""#),
    ];
    let (_, children) = answer(&messages, 0);
    let Element::Act { press, .. } = &children[0] else {
        panic!("the act: {:?}", children[0])
    };
    let a2ui::Json::Array(flags) = press.context.get("flags").expect("flags") else {
        panic!("the flags list: {:?}", press.context)
    };
    assert_eq!(flags[1], a2ui::Json::String("green".to_string()));
}

#[test]
fn an_update_keeps_the_tree_and_moves_one_word() {
    // The live stream of the room: a later list replaces the components
    // it names and keeps the rest, as the copied document sends the
    // pieces of a tree over several messages.
    let mut messages = room();
    messages.push(components(
        r#"{"id":"hold","component":"Act","label":"Hold","note":"Moved on.",
            "action":{"event":{"name":"hold","context":{"reason":"Moved on."}}}}"#,
    ));
    let (_, children) = answer(&messages, 1_764_662_400);
    assert_eq!(children.len(), 5, "the tree stands: {children:?}");
    let Element::Act { notes, .. } = &children[0] else {
        panic!("the act")
    };
    assert_eq!(notes.join("|"), "Moved on.");
}

#[test]
fn the_root_may_arrive_in_a_later_list() {
    // The copied document: one of the lists must hold the root, not each.
    let messages = vec![
        CREATE.to_string(),
        components(r#"{"id":"answer-1","component":"Reply","label":"Merge it"}"#),
        components(r#"{"id":"root","component":"Card","children":["answer-1"]}"#),
    ];
    let (_, children) = answer(&messages, 0);
    assert_eq!(children.len(), 1);
    let Element::Reply { label, .. } = &children[0] else {
        panic!("the chip: {:?}", children[0])
    };
    assert_eq!(label, "Merge it");
}

#[test]
fn a_word_without_its_place_drops_its_element_and_keeps_the_rest() {
    let mut messages = room();
    // /reply-2 never arrives: its chip drops, the rest of the answer
    // stands. Only the model message goes, not the tree that names it.
    messages.retain(|m| !m.contains(r#""path":"/reply-2""#));
    let (text, children) = answer(&messages, 1_764_662_400);
    assert!(text.is_some(), "the card keeps its words");
    assert_eq!(children.len(), 4, "the lost chip dropped: {children:?}");
}

#[test]
fn a_surface_without_a_root_fails_to_plain() {
    let messages = vec![
        CREATE.to_string(),
        components(r#"{"id":"answer-1","component":"Reply","label":"Merge it"}"#),
    ];
    match drawn(&messages, 0) {
        Drawing::Plain { text } => assert_eq!(text, "not available"),
        Drawing::Card(card) => panic!("no root stands: {card:?}"),
    }
}

#[test]
fn a_root_that_is_not_a_card_fails_to_plain() {
    let messages = vec![
        CREATE.to_string(),
        components(
            r#"{"id":"root","component":"Act","label":"Approve",
                "action":{"event":{"name":"start"}}}"#,
        ),
    ];
    match drawn(&messages, 0) {
        Drawing::Plain { text } => assert_eq!(text, "not available"),
        Drawing::Card(card) => panic!("the root is a card or nothing: {card:?}"),
    }
}

#[test]
fn a_part_holding_children_it_may_not_hold_never_enters() {
    // The catalog is checked at the edge (spec §7.3): an Act declares
    // a label, a note and an action, and a component that carries
    // children anyway is refused before it reaches the room. The
    // renderer trusts that edge and draws only what the parent's
    // allowed list lets stand, reading the lists off the catalog data.
    let catalog = chat();
    let mut reader = Reader::new(catalog);
    reader
        .apply(&Message::parse(CREATE).expect("the create"))
        .expect("the surface");
    let held = Message::parse(&components(
        r#"{"id":"root","component":"Card","children":["hold"]},
           {"id":"hold","component":"Act","label":"Hold","children":["deep"],
            "action":{"event":{"name":"hold"}}},
           {"id":"deep","component":"Act","label":"Deeper","action":{"event":{"name":"hold"}}}"#,
    ))
    .expect("the message parses");
    assert!(
        reader.apply(&held).is_err(),
        "an Act holding children is not a component of this catalog"
    );
}

#[test]
fn open_url_is_never_run_by_the_renderer() {
    // A call of the gesture function where a word stands is no word:
    // the element drops, its brothers stay. openUrl opens only from the
    // person's own hand, in the browser, on a press.
    let messages = vec![
        CREATE.to_string(),
        components(
            r#"{"id":"root","component":"Card","children":["bad","good"]},
               {"id":"bad","component":"Reply",
                "label":{"@call":"openUrl","args":{"url":"https://tehas.app"}}},
               {"id":"good","component":"Reply","label":"Merge it"}"#,
        ),
    ];
    let (_, children) = answer(&messages, 0);
    assert_eq!(children.len(), 1, "the openUrl word fell: {children:?}");
}

#[test]
fn a_request_for_more_places_than_the_ceiling_drops_its_element() {
    // The catalog asks digits of at least zero and sets no maximum,
    // and the count rides the agent's own stream: a request past the
    // ceiling is no word. The element falls, its brothers stand.
    let messages = vec![
        CREATE.to_string(),
        components(
            r#"{"id":"root","component":"Card","children":["big","good"]},
               {"id":"big","component":"Reply",
                "label":{"@call":"formatNumber","args":{"value":7,"digits":1001}}},
               {"id":"good","component":"Reply","label":"Merge it"}"#,
        ),
    ];
    let (_, children) = answer(&messages, 0);
    assert_eq!(children.len(), 1, "the huge digits fell: {children:?}");
    let Element::Reply { label, .. } = &children[0] else {
        panic!("the standing chip: {:?}", children[0])
    };
    assert_eq!(label, "Merge it");
}

#[test]
fn numbers_come_out_as_the_persons_number_words() {
    let card = |args: &str| {
        vec![
            CREATE.to_string(),
            components(&format!(
                r#"{{"id":"root","component":"Card","text":{args}}}"#
            )),
        ]
    };
    let (text, _) = answer(
        &card(r#"{"@call":"formatNumber","args":{"value":1234567,"digits":0}}"#),
        0,
    );
    assert_eq!(text.as_deref(), Some("1,234,567"));
    let (text, _) = answer(
        &card(r#"{"@call":"formatNumber","args":{"value":1234.5,"digits":2}}"#),
        0,
    );
    assert_eq!(text.as_deref(), Some("1,234.50"));
    let (text, _) = answer(
        &card(r#"{"@call":"formatNumber","args":{"value":-9876}}"#),
        0,
    );
    assert_eq!(text.as_deref(), Some("-9,876"));
    // A bound number is a number too.
    let messages = vec![
        CREATE.to_string(),
        components(
            r#"{"id":"root","component":"Card",
                "text":{"@call":"formatNumber","args":{"value":{"@path":"/tokens"},"digits":0}}}"#,
        ),
        model("/tokens", "4211"),
    ];
    let (text, _) = answer(&messages, 0);
    assert_eq!(text.as_deref(), Some("4,211"));
}

#[test]
fn a_moment_comes_out_in_the_persons_date_words() {
    // The instant is 07:51 UTC on 2026-12-02; a person three hours east
    // reads it as the evening. The shell gives now and the offset; the
    // module reads no clock of its own.
    let catalog = chat();
    let mut reader = Reader::new(catalog.clone());
    for text in [
        CREATE,
        r#"{"version":"1.0","updateComponents":{"surfaceId":"s","components":[
            {"id":"root","component":"Card",
             "text":{"@call":"formatDate","args":{"value":"2026-12-02T07:51:00Z","style":"dateTime"}}}]}}"#,
    ] {
        reader
            .apply(&Message::parse(text).expect("the fixture parses"))
            .expect("the fixture applies");
    }
    let surface = reader.surface("s").expect("the surface");
    let Drawing::Card(card) = render(&catalog, surface, 0, 180) else {
        panic!("the card draws")
    };
    assert_eq!(card.text.as_deref(), Some("2026-12-02 10:51"));
    let Drawing::Card(card) = render(&catalog, surface, 0, -120) else {
        panic!("the card draws")
    };
    assert_eq!(
        card.text.as_deref(),
        Some("2026-12-02 05:51"),
        "a person west reads the morning, the day stands"
    );
    // The epoch seconds of a moment read too, for the day words alone:
    // 1764661860 is 07:51 UTC on 2025-12-02.
    let mut reader = Reader::new(catalog.clone());
    reader
        .apply(&Message::parse(CREATE).unwrap())
        .expect("the surface");
    reader
        .apply(
            &Message::parse(
                r#"{"version":"1.0","updateComponents":{"surfaceId":"s","components":[
                    {"id":"root","component":"Card",
                     "text":{"@call":"formatDate","args":{"value":1764661860,"style":"date"}}}]}}"#,
            )
            .unwrap(),
        )
        .expect("the card");
    let surface = reader.surface("s").expect("the surface");
    let Drawing::Card(card) = render(&catalog, surface, 0, 0) else {
        panic!("the card draws")
    };
    assert_eq!(card.text.as_deref(), Some("2025-12-02"));
}

#[test]
fn a_moment_written_with_its_zone_offset_reads_too() {
    // Beside the Z form: 10:51 in a zone three hours east is 07:51
    // UTC, and 02:51 five hours west is the same moment. The person's
    // own offset stays 0: the instant carries its zone, not the shell.
    for text in [
        r#""2025-12-02T10:51:00+03:00""#,
        r#""2025-12-02T02:51:00-05:00""#,
    ] {
        let messages = vec![
            CREATE.to_string(),
            components(&format!(
                r#"{{"id":"root","component":"Card","text":
                    {{"@call":"formatDate","args":{{"value":{text},"style":"dateTime"}}}}}}"#
            )),
        ];
        let Drawing::Card(card) = drawn(&messages, 0) else {
            panic!("the card draws for {text}")
        };
        assert_eq!(
            card.text.as_deref(),
            Some("2025-12-02 07:51"),
            "the offset instant reads: {text}"
        );
    }
}

#[test]
fn a_moment_against_now_says_minutes_hours_days() {
    let now = 1_764_662_400_i64; // 2025-12-02 08:00 UTC
    let at = |value: &str| {
        vec![
            CREATE.to_string(),
            components(&format!(
                r#"{{"id":"root","component":"Card","text":
                    {{"@call":"formatRelativeTime","args":{{"value":{value}}}}}}}"#
            )),
        ]
    };
    let says = |value: &str, now: i64| {
        let (text, _) = answer(&at(value), now);
        text.expect("the word")
    };
    assert_eq!(says(&(now - 30).to_string(), now), "just now");
    assert_eq!(says(&(now - 3 * 60).to_string(), now), "3 minutes ago");
    assert_eq!(says(&(now - 2 * 3600).to_string(), now), "2 hours ago");
    assert_eq!(says(&(now - 5 * 86400).to_string(), now), "5 days ago");
    assert_eq!(
        says(&(now - 40 * 86400).to_string(), now),
        "2025-10-23",
        "an old moment says its date"
    );
    // The string form of a moment reads too: 08:00 minus 07:51 is nine.
    assert_eq!(says(r#""2025-12-02T07:51:00Z""#, now), "9 minutes ago");
}

#[test]
fn a_template_draws_its_component_once_per_item() {
    // Bound words inside resolve from the item as its own document; the
    // renderer's @index gives the place.
    let messages = vec![
        CREATE.to_string(),
        components(
            r#"{"id":"root","component":"Card","children":["row"]},
               {"id":"row","component":"Card",
                "children":{"componentId":"line","path":"/items"}},
               {"id":"line","component":"Card",
                "text":{"@call":"formatNumber","args":{"value":{"@call":"@index","args":{"offset":1}}}},
                "children":["plan"]},
               {"id":"plan","component":"ReleasePlan","title":{"@path":"/word"},
                "entries":{"@path":"/marks"}}"#,
        ),
        model(
            "/items",
            r#"[{"word":"Alpha","marks":["one","two"]},
                {"word":"Beta","marks":["three"]},
                {"word":"Gamma","marks":["four","five","six"]}]"#,
        ),
    ];
    let (_, children) = answer(&messages, 0);
    assert_eq!(children.len(), 1);
    let Element::Card(row) = &children[0] else {
        panic!("the row card: {:?}", children[0])
    };
    assert_eq!(row.children.len(), 3, "one line per item");
    for (number, line) in row.children.iter().enumerate() {
        let Element::Card(under) = line else {
            panic!("a card per item: {line:?}")
        };
        assert_eq!(
            under.text.as_deref(),
            Some((number + 1).to_string().as_str()),
            "@index with its offset gives the place"
        );
        let Element::ReleasePlan { title, .. } = &under.children[0] else {
            panic!("a plan under each line: {:?}", under.children)
        };
        assert_eq!(
            title,
            ["Alpha", "Beta", "Gamma"][number],
            "the bound word reads from the item"
        );
    }
    let Element::Card(beta) = &row.children[1] else {
        panic!("a card")
    };
    let Element::ReleasePlan { entries, .. } = &beta.children[0] else {
        panic!("a plan")
    };
    assert_eq!(entries.join(","), "three");
}

#[test]
fn a_bound_note_line_that_is_not_there_falls_and_the_act_stands() {
    // The press may not carry a hole; a missing line beside it is not one.
    let messages = vec![
        CREATE.to_string(),
        components(
            r#"{"id":"root","component":"Card","children":["hold"]},
               {"id":"hold","component":"Act","label":"Hold","note":{"@path":"/reason"},
                "action":{"event":{"name":"hold"}}}"#,
        ),
    ];
    let (_, children) = answer(&messages, 0);
    let Element::Act { notes, .. } = &children[0] else {
        panic!("the act: {:?}", children[0])
    };
    assert!(notes.is_empty(), "the line fell, the act stands");
}

#[test]
fn an_open_that_names_a_chat_without_its_number_drops() {
    let messages = vec![
        CREATE.to_string(),
        components(
            r#"{"id":"root","component":"Card","children":["bad","good"]},
               {"id":"bad","component":"Open","target":"chat","label":"Its chat"},
               {"id":"good","component":"Open","target":"chat","label":"Its chat","issue":42}"#,
        ),
    ];
    let (_, children) = answer(&messages, 0);
    assert_eq!(children.len(), 1);
    let Element::Open { issue, .. } = &children[0] else {
        panic!("the open")
    };
    assert_eq!(*issue, Some(42));
}

#[test]
fn accessibility_words_are_carried() {
    let messages = vec![
        CREATE.to_string(),
        components(
            r#"{"id":"root","component":"Card","children":["hold"],
                "@accessibility":{"label":{"@path":"/said"},"live":"polite"}},
               {"id":"hold","component":"Act","label":"Hold",
                "action":{"event":{"name":"hold"}},"@accessibility":{"hidden":true}}"#,
        ),
        model("/said", r#""The answer""#),
    ];
    let Drawing::Card(card) = drawn(&messages, 0) else {
        panic!("the card draws")
    };
    assert_eq!(
        card.say.label.as_deref(),
        Some("The answer"),
        "a bound accessible word reads from the model like any other"
    );
    assert!(card.say.live, "polite announces");
    let Element::Act { say, .. } = &card.children[0] else {
        panic!("the act")
    };
    assert!(say.hidden, "the act went quiet");
    let Drawing::Card(card) = drawn(
        &[
            CREATE.to_string(),
            components(
                r#"{"id":"root","component":"Card","text":"x",
                    "@accessibility":{"label":"Note","description":{"@path":"/d"}}}"#,
            ),
            model("/d", r#""The long words""#),
        ],
        0,
    ) else {
        panic!("the card")
    };
    assert_eq!(card.say.label.as_deref(), Some("Note"));
    assert_eq!(card.say.description.as_deref(), Some("The long words"));
    assert!(!card.say.live, "no mode says nothing, so it is off");
}

#[test]
fn the_contract_declares_the_rooms_minimal_core() {
    // The renderer contract, the rows a part writes its view against: the
    // live stream, the presses and the attachments. The helper's offers
    // are not among them: they come later as added rows of the contract.
    assert_eq!(
        a2ui::contract(),
        [Row::LiveStream, Row::Presses, Row::Attachments]
    );
}
