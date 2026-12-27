//! The parts of the ticket's page are put into the page as they are, so what
//! comes from outside has to be text in them. Every field of the view that the
//! parts are drawn from is given markup and script addresses here, one field at
//! a time. The one field that is HTML, a logbook entry's `html`, is made by the
//! server and has its law in `ticket_page.rs`.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use site::escape;

/// Ends a tag, an attribute in either quote and a text.
const MARKUP: &str = "\"'><img src=x onerror=alert(1)>&lt;</div>&";
/// What no link may lead to, as a browser would still read it.
const SCRIPTS: [&str; 9] = [
    "javascript:alert(1)",
    "JaVaScRiPt:alert(1)",
    "  javascript:alert(1)",
    "\u{1}\u{1f}javascript:alert(1)",
    "\tjava\nscr\ript:alert(1)",
    "javascript://github.com/acme/web/issues/7",
    "data:text/html,<script>alert(1)</script>",
    " DATA:text/html;base64,PHNjcmlwdD4=",
    "vbscript:x",
];
/// Like an item's address on the code host, and none.
const NEARLY: [&str; 4] = [
    "https://github.com.example.org/acme/web/issues/7",
    "https://github.com@example.org/acme/web/issues/7",
    "//example.org/acme/web/issues/7",
    "https://github.com/acme/web/issues/7#\"onclick=alert(1)",
];

/// A view with every field that a part is drawn from, each with a value of its
/// own kind.
fn view() -> Value {
    let item = "https://github.com/acme/acme-web/issues/7";
    let stage = json!({"name": "Idea", "mark": "now", "fact": {"text": "3rd", "ago": 5, "at": 5}});
    let answers = json!([{"choice": "a", "label": "Yes"}]);
    json!({
        "issue": 7, "title": "A title", "url": item, "you": "person-1", "partial": true,
        "state": {"says": "Ready", "tone": "go"},
        "lock": "A cycle runs.",
        "waits": {"text": "Waits for two."},
        "progress": {
            "stages": vec![stage; 6],
            "detail": {"at": 2, "tone": "plan", "ask": false, "ticks": {"at": 2, "total": 4}, "rows": [[
                {"kind": "what", "text": "Plans"},
                {"kind": "text", "text": "a text"},
                {"kind": "value", "pre": "in", "value": "a value", "post": "now"},
                {"kind": "link", "pre": "by", "text": "a pull", "href": item, "post": "too"},
                {"kind": "issues", "pre": "ahead", "issues": [3], "more": 4},
                {"kind": "since", "pre": "for", "at": 5},
                {"kind": "took", "pre": "took", "seconds": 60},
                {"kind": "tokens", "count": 5},
                {"kind": "round", "at": 2, "limit": 3, "stopped": true},
            ]]},
        },
        "question": {"id": 4, "why": "Only some may.", "answers": answers},
        "stop": {"why": "Only others may.", "answers": answers},
        "actions": [
            {"kind": "start", "text": "Start", "enabled": false, "why": "It runs."},
            {"kind": "hold", "text": "Hold", "enabled": false, "why": "It is held."},
            {"kind": "reply", "text": "Reply", "enabled": false, "why": "It waits."},
        ],
        "chat": [
            {"kind": "press", "at": 5, "who": "person-1", "text": "held it", "logged": item},
            {"kind": "line", "at": 5, "text": "asked", "logged": item},
        ],
        "logbook": [
            {"kind": "hold", "at": 5, "who": "person-2", "url": item, "html": "<p>a</p>", "more": 3},
        ],
    })
}

/// The JSON pointer of every value in `v` that holds no other, but `html`.
fn leaves(v: &Value, at: &str, out: &mut Vec<String>) {
    match v {
        Value::Object(o) => {
            for (k, v) in o.iter().filter(|(k, _)| *k != "html") {
                leaves(v, &format!("{at}/{k}"), out);
            }
        }
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                leaves(v, &format!("{at}/{i}"), out);
            }
        }
        _ => out.push(at.to_owned()),
    }
}

fn keys(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(o) => {
            out.extend(o.keys().cloned());
            o.values().for_each(|v| keys(v, out));
        }
        Value::Array(a) => a.iter().for_each(|v| keys(v, out)),
        _ => {}
    }
}

/// Every part of the view with `said` at `at`, its status box drawn as news and
/// as a question.
fn drawn(at: &str, said: &str) -> String {
    let both = [false, true].map(|ask| {
        let mut v = view();
        v["progress"]["detail"]["ask"] = ask.into();
        *v.pointer_mut(at).unwrap() = said.into();
        workshop::parts(&v).map(|(_, html)| html).join("\n")
    });
    both.join("\n")
}

/// The tags of `html` in their order, each with the names of its attributes:
/// what a text or a value may never change.
fn tags(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        let mut tag = String::new();
        let mut quote = None;
        let mut end = rest.len();
        for (i, c) in rest[at..].char_indices() {
            match quote {
                Some(q) if q == c => quote = None,
                Some(_) => {}
                None if c == '"' || c == '\'' => quote = Some(c),
                None => {
                    tag.push(c);
                    if c == '>' {
                        end = at + i + 1;
                        break;
                    }
                }
            }
        }
        out.push(tag);
        rest = &rest[end..];
    }
    out
}

/// A value of the view is text wherever a part draws it, in an attribute too:
/// no value makes a tag, an attribute or a link that a plain word does not. The
/// values that no part shows are named, so that one that is shown is looked for.
#[test]
fn no_value_of_the_view_is_markup_in_a_part() {
    let mut all = Vec::new();
    leaves(&view(), "", &mut all);
    let mut unseen = BTreeSet::new();
    for at in &all {
        let plain = tags(&drawn(at, "x"));
        for said in [MARKUP].iter().chain(&SCRIPTS).chain(&NEARLY) {
            // An address of the web is one where the status box links it.
            if at.ends_with("/href") && said.starts_with("https://github.com") {
                continue;
            }
            assert_eq!(tags(&drawn(at, said)), plain, "{at}: {said:?}");
        }
        let html = drawn(at, MARKUP);
        assert!(!html.contains(MARKUP), "{at}: {html}");
        let in_json = json!(MARKUP).to_string();
        let shown = [MARKUP, in_json.trim_matches('"')].map(escape);
        let is_text = view().pointer(at).unwrap().is_string();
        if is_text && !shown.iter().any(|s| html.contains(s)) {
            let name = |p: &str| if p.parse::<u8>().is_ok() { "*" } else { p }.to_owned();
            unseen.insert(at.split('/').map(name).collect::<Vec<_>>().join("/"));
        }
    }
    let unseen: Vec<&str> = unseen.iter().map(String::as_str).collect();
    assert_eq!(
        unseen,
        [
            "/chat/*/kind",
            "/chat/*/logged",
            "/logbook/*/url",
            "/progress/detail/rows/*/*/href",
            "/progress/detail/rows/*/*/kind",
            "/progress/detail/tone",
            "/progress/stages/*/mark",
            "/url",
        ]
    );
}

/// Every field that the drawing of the parts reads is in [`view`], so that a new
/// one is given markup too.
#[test]
fn the_law_of_the_parts_knows_every_field_they_are_drawn_from() {
    let folders = crate::pages_frozen::sources(&["tehas-interface-pages"]);
    let source = std::fs::read_to_string(folders[0].join("ticket_parts.rs")).unwrap();
    let indexed = source
        .split("[\"")
        .skip(1)
        .filter_map(|s| s.split_once("\"]"));
    let indexed = indexed.map(|(key, _)| key);
    let asked = source.split("text(").skip(1).filter_map(|s| {
        let (args, _) = s.split_once("\")")?;
        args.rsplit_once(", \"").map(|(_, key)| key)
    });
    let word = |k: &&str| !k.is_empty() && k.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    let read: BTreeSet<String> = indexed
        .chain(asked)
        .filter(word)
        .map(str::to_owned)
        .collect();
    assert!(
        read.contains("logged") && read.contains("choice"),
        "{read:?}"
    );
    let mut known = BTreeSet::new();
    keys(&view(), &mut known);
    let new: Vec<_> = read.difference(&known).collect();
    assert!(new.is_empty(), "put into the view of this law: {new:?}");
}
