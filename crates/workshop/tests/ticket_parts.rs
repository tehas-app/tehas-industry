//! The ticket page's parts as the server renders them (src/ticket_parts.rs):
//! the head, the progress line and the logbook, and what a stream re-sends
//! when a view changes.
//!
//! The views here are the ones `assets/ticket.test.html` checks in a
//! browser. Their parts are written to `assets/ticket.parts.test.js`, which
//! the test page loads, and the last test fails when that file is not what
//! the renderer writes now. To write it again:
//! `UPDATE_TICKET_PARTS=1 cargo test -p workshop --test ticket_parts`.

use serde_json::{Value, json};
use workshop::markdown::{self, Refs};
use workshop::pages;
use workshop::ticket_parts::{self, Sent};

/// The test page's clock.
const NOW: i64 = 1_762_310_000;

fn long() -> String {
    format!(
        "A very long word: {} and a long line of words that goes on and on past the edge of any phone.",
        "x".repeat(300)
    )
}

fn entry(at: i64, who: &str, kind: &str, text: &str, url: &str) -> Value {
    json!({
        "at": at, "who": who, "kind": kind, "text": text,
        "html": markdown::render(text, Refs::Tickets), "url": url,
    })
}

/// The view the test page starts from, as `view()` there builds it.
fn view() -> Value {
    let long = long();
    json!({
        "factory": "acme-web",
        "issue": 398,
        "title": format!("Ticket view page and chat with history {long}"),
        "url": "https://github.com/acme/acme-web/issues/398",
        "you": "janit",
        "managed": true,
        "state": { "says": "Assigned to be worked on", "tone": "go" },
        "lock": null,
        "logbook": [
            entry(1_762_290_000, "janit", "opened", &format!("What it asks for. {long}"), "https://github.com/acme/acme-web/issues/398"),
            entry(1_762_300_000, "teammate", "", "<img src=x onerror=window.pwned=1>", "https://github.com/acme/acme-web/issues/398#issuecomment-1"),
            entry(1_762_300_200, "janit", "hold", "janit held this: waits", "https://github.com/acme/acme-web/issues/398#issuecomment-2"),
        ],
    })
}

fn with(over: Value) -> Value {
    let mut v = view();
    for (k, x) in over.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn stages(marks: [&str; 6], facts: Vec<Value>, names: [Option<&str>; 6]) -> Value {
    let keys = ["proto", "line", "plan", "prod", "review", "ship"];
    let base = [
        "Prototype",
        "In line",
        "Planning",
        "Production",
        "Review",
        "Shipped",
    ];
    (0..6)
        .map(|i| {
            json!({
                "key": keys[i],
                "name": names[i].unwrap_or(base[i]),
                "mark": marks[i],
                "fact": facts.get(i).cloned().unwrap_or(json!({"text": ""})),
            })
        })
        .collect()
}

const NO_NAMES: [Option<&str>; 6] = [None; 6];

fn production() -> Value {
    json!({
        "stages": stages(["skip", "done", "done", "now", "todo", "todo"], vec![json!({"text": "none"}), json!({"text": ""}), json!({"text": "3 turns"}), json!({"text": "step 9 of 11"})], NO_NAMES),
        "detail": {
            "at": 3, "tone": "prod", "ask": false,
            "rows": [[
                {"kind": "what", "text": "Reviewing through lenses"},
                {"kind": "round", "at": 2, "limit": 3, "stopped": false},
                {"kind": "since", "pre": "this step ", "at": NOW - 18 * 60},
            ]],
            "ticks": {"at": 9, "total": 11},
        },
    })
}

fn stopped() -> Value {
    json!({
        "stages": stages(["skip", "done", "done", "stop", "todo", "todo"], vec![json!({"text": "none"}), json!({"text": ""}), json!({"text": "3 turns"}), json!({"text": "at step 10 of 11", "ago": NOW - 3600})], [None, None, None, Some("Production · stopped"), None, None]),
        "detail": {
            "at": 3, "tone": "stop", "ask": false,
            "rows": [
                [{"kind": "what", "text": "Stopped while fixing review findings"}, {"kind": "round", "at": 3, "limit": null, "stopped": true}],
                [{"kind": "value", "pre": "", "value": "Waits on a person:", "post": " retry or change it from the chat"}],
            ],
            "ticks": null,
        },
    })
}

fn shipped() -> Value {
    json!({
        "stages": stages(["skip", "done", "done", "done", "done", "done"], vec![json!({"text": "none"}), json!({"text": ""}), json!({"text": "3 turns"}), json!({"text": "11 steps"}), json!({"text": "merged"}), json!({"text": "", "at": NOW - 600})], NO_NAMES),
        "detail": {
            "at": 5, "tone": "ship", "ask": false,
            "rows": [
                [{"kind": "what", "text": "Shipped"}, {"kind": "link", "pre": "merged ", "text": "#461", "href": "https://github.com/acme/acme-web/pull/461", "post": " by janit"}, {"kind": "value", "pre": "in ", "value": "0.9 Ripeä Ilves", "post": ""}],
                [{"kind": "took", "pre": "planning ", "seconds": 2460}, {"kind": "took", "pre": "production ", "seconds": 8760}, {"kind": "tokens", "count": 1_800_000}],
            ],
            "ticks": null,
        },
    })
}

fn in_line() -> Value {
    json!({
        "stages": stages(["skip", "now", "todo", "todo", "todo", "todo"], vec![json!({"text": "none"}), json!({"text": "3rd"})], NO_NAMES),
        "detail": {"at": 1, "tone": "line", "ask": false, "rows": [[{"kind": "what", "text": "3rd in line"}, {"kind": "issues", "pre": "ahead: ", "issues": [401, 402], "more": 4}]], "ticks": null},
    })
}

fn review() -> Value {
    json!({
        "stages": stages(["skip", "done", "done", "done", "wait", "todo"], vec![json!({"text": "none"}), json!({"text": ""}), json!({"text": "skipped"}), json!({"text": "11 steps"}), json!({"text": "waits on a person"})], NO_NAMES),
        "detail": {"at": 4, "tone": "review", "ask": true, "rows": [[{"kind": "what", "text": "Waiting for a person to merge"}, {"kind": "link", "pre": "", "text": "#461", "href": "https://github.com/acme/acme-web/pull/461", "post": " is ready for review"}]], "ticks": null},
    })
}

/// Shipped, with markup in its text and a script link, an unknown mark and
/// an unknown tone.
fn hostile() -> Value {
    let mut bad = shipped();
    bad["detail"]["rows"][0][0]["text"] = json!("<img src=x onerror=window.pwned=1>");
    bad["detail"]["rows"][0][1]["href"] = json!("javascript:window.pwned=1");
    bad["stages"][2]["fact"]["text"] = json!("<img src=x onerror=window.pwned=1>");
    bad["stages"][3]["mark"] = json!("x onclick");
    bad["detail"]["tone"] = json!("x onclick");
    bad
}

fn progress_of(p: Value) -> String {
    ticket_parts::progress(&with(json!({ "progress": p })))
}

#[test]
fn production_draws_the_step_its_rounds_its_time_and_its_ticks() {
    let html = progress_of(production());
    for want in [
        "<li class=\"tk-sn tk-m-skip tk-c-proto\">",
        "<li class=\"tk-sn tk-m-done tk-c-line\"><span class=\"tk-dot\" aria-hidden=\"true\">✓</span><b>In line</b><small>&nbsp;</small></li>",
        "<li class=\"tk-sn tk-m-now tk-c-prod\" aria-current=\"step\">",
        "<b>Production</b><small>step 9 of 11</small>",
        "<div class=\"tk-detail tk-c-prod\" id=\"tk-status\">",
        "<span class=\"tk-what\">Reviewing through lenses</span>",
        "round <b>2 of 3</b><span class=\"tk-rounds\" aria-hidden=\"true\"><i class=\"d\"></i><i class=\"n\"></i><i></i></span>",
        &format!(
            "this step <b class=\"tk-live\" data-kind=\"since\" data-at=\"{}\"></b>",
            NOW - 18 * 60
        ),
        "<div class=\"tk-usl\">step 9 of 11</div>",
        "<button type=\"button\" class=\"tk-hide\" aria-controls=\"tk-status\" aria-expanded=\"true\">Hide status</button>",
    ] {
        assert!(html.contains(want), "{want}\n in {html}");
    }
    assert_eq!(html.matches("aria-current").count(), 1);
    let ticks = html.split("tk-ticks").nth(1).unwrap();
    let ticks = ticks.split("</div>").next().unwrap();
    assert_eq!(ticks.matches("<i").count(), 11, "{ticks}");
    assert_eq!(ticks.matches("class=\"d\"").count(), 8, "{ticks}");
    assert_eq!(ticks.matches("class=\"n\"").count(), 1, "{ticks}");
    assert!(!html.contains("data-partial"));
}

#[test]
fn a_stop_is_red_never_ticked_and_without_a_tick_row() {
    let html = progress_of(stopped());
    assert!(html.contains(&format!(
        "<li class=\"tk-sn tk-m-stop tk-c-prod\" aria-current=\"step\"><span class=\"tk-dot\" aria-hidden=\"true\">!</span><b>Production · stopped</b><small>at step 10 of 11, <span class=\"tk-live\" data-kind=\"ago\" data-at=\"{}\"></span></small></li>",
        NOW - 3600
    )), "{html}");
    assert!(
        html.contains("<div class=\"tk-detail tk-c-stop\""),
        "{html}"
    );
    assert!(
        !html.contains("tk-ticks") && !html.contains("tk-rounds"),
        "{html}"
    );
    assert!(
        html.contains("round <b>3</b>"),
        "a round limit was guessed: {html}"
    );
    assert!(
        html.contains(
            "<span class=\"tk-q\"><b>Waits on a person:</b> retry or change it from the chat</span>"
        ),
        "{html}"
    );
    assert!(html.contains("tk-m-todo tk-c-review"), "{html}");
}

#[test]
fn shipped_and_review_say_who_and_link_out() {
    let html = progress_of(shipped());
    assert!(html.contains("<span class=\"tk-q\">merged <a href=\"https://github.com/acme/acme-web/pull/461\" rel=\"noreferrer\">#461</a> by janit</span>"), "{html}");
    assert!(html.contains("in <b>0.9 Ripeä Ilves</b>"), "{html}");
    assert!(
        html.contains("planning <b data-took=\"2460\"></b>"),
        "{html}"
    );
    assert!(html.contains("tokens <b>1.8 M</b>"), "{html}");
    assert!(
        html.contains(&format!("<span data-when=\"{}\"></span>", NOW - 600)),
        "{html}"
    );
    let html = progress_of(review());
    assert!(
        html.contains("<div class=\"tk-ask\"><b>Waiting for a person to merge</b>"),
        "{html}"
    );
    assert!(html.contains("tk-m-wait tk-c-review"), "{html}");
}

#[test]
fn the_tickets_ahead_are_links_to_their_pages() {
    let html = progress_of(in_line());
    assert!(html.contains("<span class=\"tk-q\">ahead: <a href=\"401\">#401</a>, <a href=\"402\">#402</a> and 4 more</span>"), "{html}");
}

#[test]
fn tokens_are_short() {
    let count = |n: u64| {
        let mut p = shipped();
        p["detail"]["rows"][1][2]["count"] = json!(n);
        progress_of(p)
    };
    assert!(count(950).contains("tokens <b>950</b>"));
    assert!(count(12_400).contains("tokens <b>12.4 k</b>"));
    assert!(count(2_000).contains("tokens <b>2 k</b>"));
    assert!(count(1_000_000).contains("tokens <b>1 M</b>"));
}

#[test]
fn the_line_is_text_and_links_go_only_to_the_web() {
    let html = progress_of(hostile());
    assert!(!html.contains("<img"), "{html}");
    assert!(
        html.contains("&lt;img src=x onerror=window.pwned=1&gt;"),
        "{html}"
    );
    assert!(!html.contains("javascript:"), "{html}");
    assert!(html.contains("<span>#461</span>"), "{html}");
    assert!(html.contains("tk-sn tk-m-todo tk-c-prod"), "{html}");
    assert!(html.contains("tk-detail tk-c-idle"), "{html}");
    for href in [
        "//evil.example",
        "data:text/html,x",
        "https://",
        "https://a b",
        "https://a\"b",
    ] {
        let mut p = shipped();
        p["detail"]["rows"][0][1]["href"] = json!(href);
        let html = progress_of(p);
        assert!(
            html.contains("<span>#461</span>"),
            "{href} made a link: {html}"
        );
    }
}

#[test]
fn what_is_left_out_is_not_drawn() {
    let mut bare = production();
    bare["detail"]["rows"] = json!([[{"kind": "what", "text": "Reviewing through lenses"}]]);
    bare["detail"]["ticks"] = Value::Null;
    let html = progress_of(bare);
    assert!(
        !html.contains("tk-ticks") && !html.contains("tk-rounds") && !html.contains("tk-live"),
        "{html}"
    );
    // A line of no data, or of the wrong number of stages, is no line; a
    // full view leaves its place empty and hidden.
    let mut short = production();
    short["stages"].as_array_mut().unwrap().pop();
    for v in [
        view(),
        with(json!({"progress": short})),
        with(json!({"progress": {"stages": []}})),
    ] {
        assert_eq!(
            ticket_parts::progress(&v),
            "<div data-part=\"progress\" hidden></div>"
        );
    }
    // An unknown kind of part is left out.
    let mut odd = production();
    odd["detail"]["rows"] = json!([[{"kind": "script", "text": "<b>"}]]);
    assert!(progress_of(odd).contains("<div class=\"tk-dl\"></div>"));
}

#[test]
fn a_first_view_holds_the_place_of_the_line_and_marks_its_parts() {
    let first = with(json!({"partial": true, "progress": null}));
    let [head, progress, logbook] = ticket_parts::parts(&first);
    assert!(
        head.1
            .starts_with("<div class=\"tk-head\" data-part=\"head\" data-partial>"),
        "{}",
        head.1
    );
    assert_eq!(
        progress.1,
        "<section class=\"tk-progress tk-pending\" data-part=\"progress\" data-partial aria-label=\"Where the ticket is in the factory\" aria-busy=\"true\"></section>"
    );
    assert!(
        logbook
            .1
            .contains("data-part=\"logbook\" data-partial data-count=\"3\""),
        "{}",
        logbook.1
    );
}

#[test]
fn the_head_is_text_and_links_only_to_github() {
    let html = ticket_parts::head(&with(json!({"title": "<img src=x onerror=boom> & co"})));
    assert!(html.contains("<h1><a href=\"https://github.com/acme/acme-web/issues/398\" rel=\"noreferrer\">#398</a> &lt;img src=x onerror=boom&gt; &amp; co</h1>"), "{html}");
    assert!(
        html.contains("<span class=\"tk-state\" data-tone=\"go\">Assigned to be worked on</span>"),
        "{html}"
    );
    assert!(html.contains("<a class=\"tk-github\" href=\"https://github.com/acme/acme-web/issues/398\" target=\"_blank\" rel=\"noopener noreferrer\">Open on GitHub ↗</a>"), "{html}");
    for url in [
        "javascript:alert(1)",
        "https://github.com.evil/a/b/issues/1",
        "https://github.com/a/b/issues/1x",
        "https://github.com/a/b/c/issues/1",
        "https://github.com/a\"/b/issues/1",
    ] {
        let html = ticket_parts::head(&with(json!({ "url": url })));
        assert!(!html.contains("<a"), "{url} made a link: {html}");
        assert!(html.contains("<h1>#398 "), "{html}");
    }
}

#[test]
fn github_urls_are_issues_pulls_and_their_comments() {
    for ok in [
        "https://github.com/acme/acme-web/issues/398",
        "https://github.com/acme/acme.web_2/pull/1",
        "https://github.com/acme/acme-web/issues/398#issuecomment-12",
    ] {
        assert!(ticket_parts::github_url(ok), "{ok}");
    }
    for bad in [
        "http://github.com/acme/acme-web/issues/398",
        "https://github.com/acme/acme-web/issues/",
        "https://github.com/acme/acme-web/commits/1",
        "https://github.com//acme-web/issues/1",
        "https://github.com/acme/acme-web/issues/1#",
        "https://github.com/acme/acme-web/issues/1#a b",
        "https://github.com/acme/acme-web/issues/1?x=1",
    ] {
        assert!(!ticket_parts::github_url(bad), "{bad}");
    }
}

#[test]
fn the_logbook_is_a_list_with_no_controls_and_its_markdown_as_rendered() {
    let html = ticket_parts::logbook(&view());
    assert!(html.contains("data-count=\"3\""), "{html}");
    assert_eq!(html.matches("<li>").count(), 3);
    for control in ["<button", "<textarea", "<input", "<form", "<select", "<img"] {
        assert!(
            !html.contains(control),
            "the logbook has a {control}: {html}"
        );
    }
    assert!(html.contains("<span><b>janit</b> opened the issue</span><a href=\"https://github.com/acme/acme-web/issues/398\" rel=\"noreferrer\" data-when=\"1762290000\"></a>"), "{html}");
    assert!(
        html.contains("<span><b>janit</b> <span class=\"tk-kind\">hold</span></span>"),
        "{html}"
    );
    assert!(
        html.contains(
            "<div class=\"md tk-md\"><p>&lt;img src=x onerror=window.pwned=1&gt;</p></div>"
        ),
        "{html}"
    );
    // An entry with no text has no body, and one that links nowhere on
    // GitHub says its time without a link.
    let html = ticket_parts::logbook(&with(json!({"logbook": [
        {"at": 1, "who": "<b>x</b>", "kind": "<i>", "text": "", "url": "javascript:x"},
    ]})));
    assert!(!html.contains("tk-md") && !html.contains("<a "), "{html}");
    assert!(
        html.contains("<b>&lt;b&gt;x&lt;/b&gt;</b> <span class=\"tk-kind\">&lt;i&gt;</span>"),
        "{html}"
    );
    assert!(html.contains("<span data-when=\"1\"></span>"), "{html}");
}

#[test]
fn a_stream_re_sends_only_what_changed() {
    let mut sent = Sent::default();
    let v = with(json!({"progress": production(), "chat": []}));
    let names = |events: &[(&'static str, Value)]| events.iter().map(|e| e.0).collect::<Vec<_>>();
    let first = sent.changed(&v);
    assert_eq!(names(&first), ["head", "progress", "logbook", "ticket"]);
    // Parts are HTML strings; the JSON leaves out what they show.
    assert!(first[1].1.as_str().unwrap().contains("tk-sn"));
    let json = &first[3].1;
    assert!(
        json.get("progress").is_none() && json.get("logbook").is_none(),
        "{json}"
    );
    assert_eq!(json["title"], v["title"]);
    // Nothing changed: nothing is sent.
    assert!(sent.changed(&v).is_empty());
    // The queue moved the line: that part alone.
    let moved = with(json!({"progress": stopped(), "chat": []}));
    assert_eq!(names(&sent.changed(&moved)), ["progress"]);
    // A message in the chat: the JSON alone.
    let said = with(json!({"progress": stopped(), "chat": [{"kind": "say", "text": "hi"}]}));
    assert_eq!(names(&sent.changed(&said)), ["ticket"]);
    // A new state: the head and the JSON, which holds the lock and actions.
    let mut run = said.clone();
    run["state"] = json!({"says": "Being worked on", "tone": "run"});
    assert_eq!(names(&sent.changed(&run)), ["head", "ticket"]);
    // A stream of its own starts from nothing.
    assert_eq!(Sent::default().changed(&run).len(), 4);
}

/// The views the browser test page draws, by the names it uses.
fn page_views() -> Vec<(&'static str, Value)> {
    let md = "## Plan\n\n- **one** step, see #405\n- `code` and [a link](https://example.org/x)\n\n<img src=x onerror=window.pwned=1>";
    vec![
        ("base", view()),
        (
            "title_img",
            with(json!({"title": "<img src=x onerror=window.pwned=1>"})),
        ),
        (
            "markdown",
            with(json!({"logbook": [entry(1, "janit", "opened", md, "")]})),
        ),
        (
            "running",
            with(json!({"state": {"says": "Being worked on", "tone": "run"}})),
        ),
        (
            "planned",
            with(json!({"state": {"says": "Being planned", "tone": "run"}})),
        ),
        ("production", with(json!({"progress": production()}))),
        ("stopped", with(json!({"progress": stopped()}))),
        ("shipped", with(json!({"progress": shipped()}))),
        ("in_line", with(json!({"progress": in_line()}))),
        ("review", with(json!({"progress": review()}))),
        ("hostile", with(json!({"progress": hostile()}))),
        ("partial", with(json!({"partial": true, "progress": null}))),
        (
            "partial_older",
            with(json!({"partial": true, "progress": null, "title": "older"})),
        ),
    ]
}

/// The inside of the page's `<main>`, as the server's template writes it.
fn skeleton() -> String {
    let page = pages::ticket("acme-web", 398, Some("janit"));
    let main = page.split("<main ").nth(1).unwrap();
    let inside = main.split_once('>').unwrap().1;
    inside.split("</main>").next().unwrap().trim().to_owned()
}

fn page_fixtures() -> String {
    let parts: serde_json::Map<String, Value> = page_views()
        .into_iter()
        .map(|(name, v)| {
            let p: serde_json::Map<String, Value> = ticket_parts::parts(&v)
                .into_iter()
                .map(|(k, html)| (k.to_owned(), Value::String(html)))
                .collect();
            (name.to_owned(), Value::Object(p))
        })
        .collect();
    format!(
        "// Written by tests/ticket_parts.rs from the server's renderer: the\n\
         // page's skeleton and the parts ticket.test.html sends on its stand-in\n\
         // streams. Do not edit; write it again with\n\
         // UPDATE_TICKET_PARTS=1 cargo test -p workshop --test ticket_parts\n\
         \"use strict\";\n\nconst SKELETON = {};\n\nconst PARTS = {};\n",
        Value::String(skeleton()),
        serde_json::to_string_pretty(&Value::Object(parts)).unwrap()
    )
}

#[test]
fn the_skeleton_holds_every_part_s_place() {
    let s = skeleton();
    for part in ticket_parts::PARTS {
        assert_eq!(
            s.matches(&format!("data-part=\"{part}\" data-partial"))
                .count(),
            1,
            "{part}: {s}"
        );
    }
    assert!(
        s.contains("<h1>#398</h1>") && s.contains("data-chat"),
        "{s}"
    );
    let page = pages::ticket("acme-web", 398, Some("janit"));
    assert!(
        page.contains("class=\"tk\"") && page.contains("aria-busy=\"true\""),
        "{page}"
    );
}

#[test]
fn the_browser_test_page_draws_what_the_renderer_writes() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/ticket.parts.test.js");
    let want = page_fixtures();
    if std::env::var_os("UPDATE_TICKET_PARTS").is_some() {
        std::fs::write(path, &want).unwrap();
    }
    let have = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        have == want,
        "assets/ticket.parts.test.js is not what the renderer writes; run \
         UPDATE_TICKET_PARTS=1 cargo test -p workshop --test ticket_parts"
    );
}
