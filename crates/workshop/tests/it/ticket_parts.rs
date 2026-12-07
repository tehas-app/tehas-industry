//! The ticket page's parts as the server renders them (src/ticket_parts.rs):
//! the head, the progress line, the chat and the logbook, and what a stream
//! re-sends when a view changes.
//!
//! The views here are the ones `assets/ticket.test.html` checks in a
//! browser. Their parts are written to `assets/ticket.parts.test.js`, which
//! the test page loads, and the last test fails when that file is not what
//! the renderer writes now. To write it again:
//! `UPDATE_TICKET_PARTS=1 cargo test -p workshop --test it ticket_parts::`.

use serde_json::{Value, json};
use site::markdown::{self, Refs};
use workshop::Sent;
use workshop::pages;

/// The test page's clock.
const NOW: i64 = 1_762_310_000;

fn long() -> String {
    format!(
        "A very long word: {} and a long line of words that goes on and on past the edge of any phone.",
        "x".repeat(300)
    )
}

/// The person's message in the test page's chat.
fn said() -> String {
    format!("Should this wait for #423? {}", long())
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
        "you": "jules",
        "managed": true,
        "state": { "says": "Assigned to be worked on", "tone": "go" },
        "lock": null,
        "waits": null,
        "question": null,
        "actions": [
            {"kind": "start", "text": "Start", "enabled": false, "why": "It is assigned already."},
            {"kind": "hold", "text": "Hold", "enabled": true, "why": null},
            {"kind": "top", "text": "To the top", "enabled": true, "why": null},
            {"kind": "retry", "text": "Retry", "enabled": false, "why": "Only a stopped ticket can be tried again."},
            {"kind": "plan", "text": "Ask for a blueprint", "enabled": true, "why": null},
        ],
        "chat": [
            {"at": 1_762_300_000, "kind": "line", "text": "teammate asked for a blueprint", "logged": "https://github.com/acme/acme-web/issues/398#issuecomment-1"},
            {"id": 7, "at": 1_762_300_100, "kind": "say", "who": "jules", "text": said(), "logged": null},
            {"id": 8, "at": 1_762_300_200, "kind": "press", "who": "jules", "text": "jules held this: waits", "logged": "https://github.com/acme/acme-web/issues/398#issuecomment-2"},
        ],
        "assistant": {"on": false, "thinking": false},
        "logbook": [
            entry(1_762_290_000, "jules", "opened", &format!("What it asks for. {long}"), "https://github.com/acme/acme-web/issues/398"),
            entry(1_762_300_000, "teammate", "", "<img src=x onerror=window.pwned=1>", "https://github.com/acme/acme-web/issues/398#issuecomment-1"),
            entry(1_762_300_200, "jules", "hold", "jules held this: waits", "https://github.com/acme/acme-web/issues/398#issuecomment-2"),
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
    let keys = ["idea", "line", "plan", "prod", "review", "ship"];
    let base = [
        "Idea",
        "In line",
        "Blueprint",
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
        "stages": stages(["done", "done", "done", "now", "todo", "todo"], vec![json!({"text": ""}), json!({"text": ""}), json!({"text": "3 turns"}), json!({"text": "step 9 of 11"})], NO_NAMES),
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
        "stages": stages(["done", "done", "done", "stop", "todo", "todo"], vec![json!({"text": ""}), json!({"text": ""}), json!({"text": "3 turns"}), json!({"text": "at step 10 of 11", "ago": NOW - 3600})], [None, None, None, Some("Production · stopped"), None, None]),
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
        "stages": stages(["done", "done", "done", "done", "done", "done"], vec![json!({"text": ""}), json!({"text": ""}), json!({"text": "3 turns"}), json!({"text": "11 steps"}), json!({"text": "merged"}), json!({"text": "", "at": NOW - 600})], NO_NAMES),
        "detail": {
            "at": 5, "tone": "ship", "ask": false,
            "rows": [
                [{"kind": "what", "text": "Shipped"}, {"kind": "link", "pre": "merged ", "text": "#461", "href": "https://github.com/acme/acme-web/pull/461", "post": " by jules"}, {"kind": "value", "pre": "in ", "value": "0.9 Ripeä Ilves", "post": ""}],
                [{"kind": "took", "pre": "blueprint ", "seconds": 2460}, {"kind": "took", "pre": "production ", "seconds": 8760}, {"kind": "tokens", "count": 1_800_000}],
            ],
            "ticks": null,
        },
    })
}

fn in_line() -> Value {
    json!({
        "stages": stages(["done", "now", "todo", "todo", "todo", "todo"], vec![json!({"text": ""}), json!({"text": "3rd"})], NO_NAMES),
        "detail": {"at": 1, "tone": "line", "ask": false, "rows": [[{"kind": "what", "text": "3rd in line"}, {"kind": "issues", "pre": "ahead: ", "issues": [401, 402], "more": 4}]], "ticks": null},
    })
}

fn review() -> Value {
    json!({
        "stages": stages(["done", "done", "done", "done", "wait", "todo"], vec![json!({"text": ""}), json!({"text": ""}), json!({"text": "skipped"}), json!({"text": "11 steps"}), json!({"text": "waits on a person"})], NO_NAMES),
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
    workshop::progress(&with(json!({ "progress": p })))
}

#[test]
fn production_draws_the_step_its_rounds_its_time_and_its_ticks() {
    let html = progress_of(production());
    for want in [
        "<li class=\"tk-sn tk-m-done tk-c-idea\">",
        "<li class=\"tk-sn tk-m-done tk-c-line\"><span class=\"tk-dot\" aria-hidden=\"true\">✓</span><b>In line</b><small>&nbsp;</small></li>",
        "<li class=\"tk-sn tk-m-now tk-c-prod\" aria-current=\"step\">",
        "<b>Production</b><small>step 9 of 11</small>",
        "<div class=\"tk-detail tk-c-prod\" id=\"tk-status\" hidden>",
        "<span class=\"tk-what\">Reviewing through lenses</span>",
        "round <b>2 of 3</b><span class=\"tk-rounds\" aria-hidden=\"true\"><i class=\"d\"></i><i class=\"n\"></i><i></i></span>",
        &format!(
            "this step <b class=\"tk-live\" data-kind=\"since\" data-at=\"{}\"></b>",
            NOW - 18 * 60
        ),
        "<div class=\"tk-usl\">step 9 of 11</div>",
        "<button type=\"button\" class=\"tk-hide\" aria-controls=\"tk-status\" aria-expanded=\"false\">Show status</button>",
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
    assert!(html.contains("<span class=\"tk-q\">merged <a href=\"https://github.com/acme/acme-web/pull/461\" rel=\"noreferrer\">#461</a> by jules</span>"), "{html}");
    assert!(html.contains("in <b>0.9 Ripeä Ilves</b>"), "{html}");
    assert!(
        html.contains("blueprint <b data-took=\"2460\"></b>"),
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
            workshop::progress(&v),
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
    let [head, progress, chat, logbook] = workshop::parts(&first);
    assert!(
        chat.1
            .starts_with("<section class=\"tk-pane tk-chat\" data-part=\"chat\" data-partial "),
        "{}",
        chat.1
    );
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
    let html = workshop::head(&with(json!({"title": "<img src=x onerror=boom> & co"})));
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
        let html = workshop::head(&with(json!({ "url": url })));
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
        assert!(workshop::github_url(ok), "{ok}");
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
        assert!(!workshop::github_url(bad), "{bad}");
    }
}

#[test]
fn a_github_url_is_its_plain_page_or_one_comment_on_it() {
    for ok in [
        "https://github.com/Acme/Acme-Web/pull/398",
        "https://github.com/acme/acme-web/pull/398#discussion_r12",
    ] {
        assert!(workshop::github_url(ok), "{ok}");
    }
    for bad in [
        "https://github.com/acme/acme-web/issues/398/",
        "https://github.com/acme/acme-web/pull/398/files",
        "https://github.com/acme/acme-web/Pull/398",
        "https://github.com/acme/acme-web/Issues/398",
        "https://GitHub.com/acme/acme-web/issues/398",
        "https://github.com:443/acme/acme-web/issues/398",
        "https://user:token@github.com/acme/acme-web/issues/398",
        "https://gitlab.com/acme/acme-web/issues/398",
        "https://github.com/acme",
        "https://github.com/acme%20x/acme-web/issues/398",
        "https://github.com/acme@x/acme-web/issues/398",
        "https://github.com/acme/acme<b>web/issues/398",
        "https://github.com/acme/acme-web/issues/398#a#b",
        "https://github.com/acme/acme-web/issues/398#a.b",
        " https://github.com/acme/acme-web/issues/398",
        "https://github.com/acme/acme-web/issues/398\n",
    ] {
        assert!(!workshop::github_url(bad), "{bad:?}");
    }
}

/// Any run of digits is a number here, zero and leading zeros included and
/// with no limit on its length, and an owner or repository of `.` or `..`
/// passes the name rule, where the history's pull request reader and the
/// remote readers are stricter.
#[test]
fn a_github_url_takes_any_digits_and_dot_names_today() {
    for ok in [
        "https://github.com/acme/acme-web/pull/0",
        "https://github.com/acme/acme-web/issues/0398",
        "https://github.com/acme/acme-web/issues/123456789012345678901234567890",
        "https://github.com/../acme-web/issues/1",
        "https://github.com/acme/./pull/1",
    ] {
        assert!(workshop::github_url(ok), "{ok}");
    }
}

#[test]
fn the_logbook_is_a_list_with_no_controls_and_its_markdown_as_rendered() {
    let html = workshop::logbook(&view());
    assert!(html.contains("data-count=\"3\""), "{html}");
    assert_eq!(html.matches("<li>").count(), 3);
    for control in ["<button", "<textarea", "<input", "<form", "<select", "<img"] {
        assert!(
            !html.contains(control),
            "the logbook has a {control}: {html}"
        );
    }
    assert!(html.contains("<span><b>jules</b> opened the issue</span><a href=\"https://github.com/acme/acme-web/issues/398\" rel=\"noreferrer\" data-when=\"1762290000\"></a>"), "{html}");
    assert!(
        html.contains("<span><b>jules</b> <span class=\"tk-kind\">hold</span></span>"),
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
    let html = workshop::logbook(&with(json!({"logbook": [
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
    assert_eq!(names(&first), ["head", "progress", "chat", "logbook"]);
    // Parts are HTML strings, and nothing else is sent.
    assert!(first[1].1.as_str().unwrap().contains("tk-sn"));
    assert!(first.iter().all(|e| e.1.is_string()));
    // Nothing changed: nothing is sent.
    assert!(sent.changed(&v).is_empty());
    // The queue moved the line: that part alone.
    let moved = with(json!({"progress": stopped(), "chat": []}));
    assert_eq!(names(&sent.changed(&moved)), ["progress"]);
    // A message in the chat: the chat alone.
    let said = with(
        json!({"progress": stopped(), "chat": [{"id": 1, "kind": "say", "who": "jules", "text": "hi"}]}),
    );
    let events = sent.changed(&said);
    assert_eq!(names(&events), ["chat"]);
    assert!(events[0].1.as_str().unwrap().contains("<p>hi</p>"));
    // A new state: the head, and the chat, which holds the lock and actions.
    let mut run = said.clone();
    run["state"] = json!({"says": "Being worked on", "tone": "run"});
    assert_eq!(names(&sent.changed(&run)), ["head"]);
    run["lock"] = json!("A cycle runs on it.");
    assert_eq!(names(&sent.changed(&run)), ["chat"]);
    // A stream of its own starts from nothing.
    assert_eq!(Sent::default().changed(&run).len(), 4);
}

// ---- the chat ----

fn md(text: &str) -> String {
    markdown::render(text, Refs::Tickets)
}

fn answer() -> Value {
    let text = "Four things are **missing**.";
    json!({"id": 9, "at": 1_762_300_300, "kind": "assistant", "text": text, "html": md(text), "logged": null, "may_log": true})
}

fn posted_answer() -> Value {
    let mut a = answer();
    a["logged"] = json!("https://github.com/acme/acme-web/issues/398#issuecomment-3");
    a
}

fn failed_answer() -> Value {
    let text = "The assistant could not answer just now.";
    json!({"id": 10, "at": 1_762_300_400, "kind": "assistant", "text": text, "html": md(text), "logged": null, "may_log": false})
}

fn locked() -> Value {
    let mut v = with(json!({
        "lock": "A cycle runs on it. Nothing can be added to the logbook until it stops.",
        "state": {"says": "Being worked on", "tone": "run"},
    }));
    for a in v["actions"].as_array_mut().unwrap() {
        a["enabled"] = json!(false);
        a["why"] = json!("A cycle runs on it.");
    }
    v
}

/// The assistant answered, with markup and a ticket in its answer, and
/// proposed two presses, one refused; it is reading the ticket again.
fn assistant() -> Value {
    let text = format!("It waits on #423. <b>bold</b> {}", long());
    let mut v = view();
    let chat = v["chat"].as_array_mut().unwrap();
    chat.push(
        json!({"id": 9, "at": 1_762_300_300, "kind": "assistant", "text": text, "html": md(&text)}),
    );
    chat.push(json!({"id": 10, "at": 1_762_300_300, "kind": "propose", "press": {"kind": "plan"}, "text": "Ask for a blueprint", "enabled": true, "why": null}));
    chat.push(json!({"id": 11, "at": 1_762_300_300, "kind": "propose", "press": {"kind": "start"}, "text": "Start", "enabled": false, "why": "It is assigned already."}));
    v["assistant"] = json!({"on": true, "thinking": true});
    v
}

/// The assistant on, and files the person sent: a screenshot read by OCR
/// and a spreadsheet, with a name that holds markup.
fn attached() -> Value {
    let mut v = view();
    let chat = v["chat"].as_array_mut().unwrap();
    chat.push(json!({"id": 12, "at": 1_762_300_400, "kind": "file", "who": "jules", "name": "shot.png", "file_kind": "image", "size": 48_213, "how": "ocr", "text": "Sign in"}));
    chat.push(json!({"id": 13, "at": 1_762_300_400, "kind": "file", "who": "jules", "name": "<b>costs</b>.xlsx", "file_kind": "spreadsheet", "size": 2_400_000, "how": "read", "text": "Item\tCost"}));
    v["assistant"] = json!({"on": true, "thinking": false});
    v
}

#[test]
fn a_sent_file_is_a_chip_without_its_text() {
    let html = workshop::chat(&attached());
    assert!(
        html.contains("<b>shot.png</b> <span>image · 48 KB · text read by OCR</span>"),
        "{html}"
    );
    assert!(html.contains("&lt;b&gt;costs&lt;/b&gt;.xlsx"), "{html}");
    assert!(html.contains("spreadsheet · 2.3 MB</span>"), "{html}");
    assert!(
        !html.contains("Sign in") && !html.contains("Item\tCost"),
        "{html}"
    );
    // A file never goes to the logbook: its chip has no button for it.
    let chip = html.split("tk-msg me tk-file").nth(1).unwrap();
    assert!(
        !chip
            .split("</div></div>")
            .next()
            .unwrap()
            .contains("data-log"),
        "{html}"
    );
}

#[test]
fn the_box_takes_files_only_when_the_assistant_answers() {
    let on = workshop::chat(&attached());
    assert!(
        on.contains("class=\"tk-file-input\" multiple hidden accept=\".txt,"),
        "{on}"
    );
    assert!(on.contains("data-count=\"5\""), "{on}");
    assert!(
        on.contains("<button type=\"button\" class=\"tk-attach\" data-attach"),
        "{on}"
    );
    assert!(on.contains("never go to the logbook"), "{on}");
    let off = workshop::chat(&view());
    assert!(
        !off.contains("tk-file-input") && !off.contains("data-attach"),
        "{off}"
    );
}

/// A ticket the wizard filed: Withdraw and "Change it" offered or not.
fn walk(may: bool) -> Value {
    with(json!({
        "walk": {"may_withdraw": may, "may_change": may},
        "state": {"says": "Not assigned", "tone": "idle"},
    }))
}

fn edit(id: i64, saved: bool) -> Value {
    json!({"id": id, "at": 1_762_300_400, "kind": "edit", "text": "A new title and text", "title": "A better title", "body": format!("Better text {}", long()), "saved": saved})
}

fn chat_of(v: &Value) -> String {
    workshop::chat(v)
}

#[test]
fn the_chat_is_text_and_its_buttons_say_what_they_do() {
    let hostile = "<img src=x onerror=window.pwned=1> \" ' & #423";
    let v = with(json!({
        "chat": [
            {"id": 7, "at": 1, "kind": "say", "who": "<b>who</b>", "text": hostile, "logged": null},
            {"at": 2, "kind": "line", "text": hostile, "logged": "javascript:x"},
            {"id": 8, "at": 3, "kind": "press", "who": "jules", "text": "held", "logged": "javascript:alert(1)"},
            {"id": 9, "at": 4, "kind": "propose", "press": {"issue": 7, "choice": "a \"b\" <c>", "by": "jules"}, "text": "<i>x</i>", "enabled": true, "why": null},
        ],
        "lock": "<script>",
    }));
    let html = chat_of(&v);
    assert!(
        !html.contains("<img") && !html.contains("<script") && !html.contains("<i>x"),
        "{html}"
    );
    assert!(!html.contains("javascript:"), "{html}");
    assert!(
        html.contains("<div class=\"tk-who\">&lt;b&gt;who&lt;/b&gt;</div>"),
        "{html}"
    );
    // Text keeps its #N as a link to that ticket's page, relative.
    assert!(
        html.contains("&amp; <a href=\"423\">#423</a></p>"),
        "{html}"
    );
    // The dialog edits the row's own text, from an attribute that holds it whole.
    assert!(
        html.contains("data-log=\"7\" data-mine data-text=\"&lt;img src=x onerror=window.pwned=1&gt; &quot; &#39; &amp; #423\""),
        "{html}"
    );
    // A press is its JSON, escaped into the attribute.
    assert!(
        html.contains("data-press=\"{&quot;issue&quot;:7,&quot;choice&quot;:&quot;a \\&quot;b\\&quot; &lt;c&gt;&quot;,&quot;by&quot;:&quot;jules&quot;}\""),
        "{html}"
    );
    // A logged row with no address of GitHub says so, unlinked.
    assert!(
        html.contains("<span class=\"tk-filed\">In the logbook as jules</span>"),
        "{html}"
    );
}

#[test]
fn the_quick_actions_press_and_hold_asks_why() {
    let html = chat_of(&view());
    assert!(html.contains("<button type=\"button\" data-kind=\"start\" data-press=\"{&quot;kind&quot;:&quot;start&quot;}\" disabled title=\"It is assigned already.\">Start</button>"), "{html}");
    assert!(
        html.contains(
            "<button type=\"button\" data-kind=\"hold\" data-open=\"hold\">Hold</button>"
        ),
        "{html}"
    );
    assert!(
        html.contains("<form class=\"tk-reason\" data-form=\"hold\" hidden>"),
        "{html}"
    );
    // Neither Withdraw nor "Change it" unless the workshop offers them.
    assert!(
        !html.contains("data-form=\"withdraw\"") && !html.contains("data-form=\"change\""),
        "{html}"
    );
    assert!(!html.contains("data-change="), "{html}");
    let labels = chat_of(&with(json!({"managed": false, "actions": []})));
    assert!(
        !labels.contains("tk-quick") && !labels.contains("data-form"),
        "{labels}"
    );
}

#[test]
fn withdraw_and_change_come_with_their_forms_only_when_offered() {
    let html = chat_of(&walk(true));
    assert!(
        html.contains("data-kind=\"change\" data-open=\"change\""),
        "{html}"
    );
    assert!(
        html.contains("data-kind=\"withdraw\" data-open=\"withdraw\""),
        "{html}"
    );
    assert!(
        html.contains("<form class=\"tk-reason tk-walk\" data-form=\"withdraw\" hidden>"),
        "{html}"
    );
    assert!(
        html.contains("<div class=\"tk-changing\" data-form=\"change\" role=\"status\" hidden>"),
        "{html}"
    );
    assert!(
        html.contains("data-change=\"What should change in #398?\""),
        "{html}"
    );
    // The dock's opening is there, hidden, with what it offers.
    let opening = html
        .split("tk-opening")
        .nth(1)
        .unwrap()
        .split("</div></div>")
        .next()
        .unwrap();
    assert!(
        opening.starts_with("\" hidden><p>Filed as #398. Nothing is being worked on yet.</p>"),
        "{opening}"
    );
    for b in ["Ask for a blueprint", "Change it", "Withdraw"] {
        assert!(
            opening.contains(&format!(">{b}</button>")),
            "{b}: {opening}"
        );
    }
    let none = chat_of(&walk(false));
    assert!(
        !none.contains("data-open=\"withdraw\"") && !none.contains("data-open=\"change\""),
        "{none}"
    );
    assert!(none.contains(">Ask for a blueprint</button>"), "{none}");
}

#[test]
fn a_proposed_change_saves_only_while_offered_and_once() {
    let mut v = walk(true);
    v["chat"] = json!([edit(21, false)]);
    let html = chat_of(&v);
    assert!(
        html.contains(
            "<button type=\"button\" class=\"tk-choice\" data-save=\"21\">Save to GitHub</button>"
        ),
        "{html}"
    );
    let mut v = walk(false);
    v["chat"] = json!([edit(21, true), edit(22, false)]);
    let html = chat_of(&v);
    assert_eq!(html.matches("data-save=").count(), 1, "{html}");
    assert!(
        html.contains("data-save=\"22\" disabled title=\"It cannot be changed now.\""),
        "{html}"
    );
    assert!(html.contains("Saved to GitHub."), "{html}");
}

#[test]
fn a_shaped_change_names_its_plugins_in_its_head_and_shows_the_whole_text() {
    let mut v = walk(true);
    let mut shaped = edit(21, false);
    shaped["shaped_with"] = json!(["Spec interview", "Style"]);
    v["chat"] = json!([shaped, edit(22, false)]);
    let html = chat_of(&v);
    assert!(
        html.contains(
            "<div class=\"tk-who\">Proposed change · Shaped with Spec interview, Style</div>"
        ),
        "{html}"
    );
    assert_eq!(html.matches("Shaped with").count(), 1, "{html}");
    let whole = format!("<p class=\"tk-edit-body\">Better text {}</p>", long());
    assert_eq!(html.matches(&whole).count(), 2, "{html}");
    assert!(html.contains("<b>A better title</b>"), "{html}");
}

#[test]
fn a_lock_shuts_logging_but_not_talking() {
    let html = chat_of(&locked());
    assert!(html.contains("<div class=\"tk-banner lock\" role=\"status\"><b>Being worked on. </b>A cycle runs on it."), "{html}");
    assert!(html.contains("data-log=\"7\" data-mine"), "{html}");
    let log = html
        .split("data-log=\"7\"")
        .nth(1)
        .unwrap()
        .split('>')
        .next()
        .unwrap();
    assert!(log.contains(" disabled"), "{log}");
    assert!(
        html.contains("<button type=\"button\" data-send>Send</button>"),
        "{html}"
    );
    assert!(html.contains("Locked while the work runs"), "{html}");
}

#[test]
fn a_question_is_answered_by_its_buttons_unless_barred() {
    let v = with(json!({"question": {"answers": [
        {"label": "Yes", "choice": "option:1"},
        {"label": "No", "choice": "end"},
    ], "why": null}, "chat": []}));
    let html = chat_of(&v);
    let press = json!({"issue": v["issue"], "choice": "option:1", "by": v["you"]})
        .to_string()
        .replace('"', "&quot;");
    assert!(
        html.contains(&format!(
            "<button class=\"tk-choice\" type=\"button\" data-press=\"{press}\">Yes</button>"
        )),
        "{html}"
    );
    assert!(!html.contains("tk-empty"), "{html}");
    let barred = chat_of(&with(json!({"question": {
        "answers": [{"label": "Yes", "choice": "option:1"}], "why": "Not yours."}})));
    assert!(
        barred.contains("&quot;}\" disabled>Yes</button>") && barred.contains(">Not yours.</div>"),
        "{barred}"
    );
    let stop = chat_of(&with(json!({"stop": {
        "answers": [{"label": "Leave it parked", "choice": "park"}], "why": null}})));
    assert!(
        stop.contains("The factory stopped and asks what to do.")
            && stop.contains("&quot;choice&quot;:&quot;park&quot;")
            && stop.contains(">Leave it parked</button>"),
        "{stop}"
    );
}

#[test]
fn the_assistant_answers_in_markdown_and_proposes_presses() {
    let html = chat_of(&assistant());
    assert!(html.contains("<div class=\"md tk-md\"><p>It waits on <a href=\"423\">#423</a>. &lt;b&gt;bold&lt;/b&gt;"), "{html}");
    assert!(html.contains("class=\"tk-thinking\""), "{html}");
    assert!(html.contains("data-press=\"{&quot;kind&quot;:&quot;start&quot;}\" disabled title=\"It is assigned already.\">Start</button>"), "{html}");
    // An answer without may_log has no "Add to logbook".
    assert_eq!(html.matches("data-log=").count(), 1, "{html}");
    let answers = chat_of(&with(json!({"chat": [answer(), failed_answer()]})));
    assert!(
        answers.contains("data-log=\"9\" data-text=\"Four things are **missing**.\""),
        "{answers}"
    );
    assert!(!answers.contains("data-log=\"10\""), "{answers}");
    let posted = chat_of(&with(json!({"chat": [posted_answer()]})));
    assert!(posted.contains("<a href=\"https://github.com/acme/acme-web/issues/398#issuecomment-3\" rel=\"noreferrer\">In the logbook as jules</a>"), "{posted}");
}

#[test]
fn an_empty_chat_says_who_sees_it() {
    let html = chat_of(&with(
        json!({"chat": [], "assistant": {"on": true, "thinking": false}}),
    ));
    assert!(
        html.contains(
            "<p class=\"tk-empty\">Only you see this chat. Ask the assistant anything about it."
        ),
        "{html}"
    );
}

#[test]
fn the_waits_line_links_its_tickets() {
    let html = chat_of(&with(json!({"waits": {"text": "It waits on #423 <b>."}})));
    assert!(html.contains("<b>Waits. </b>It waits on <a href=\"423\">#423</a> &lt;b&gt;. The logbook stays open.</div>"), "{html}");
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
            with(json!({"logbook": [entry(1, "jules", "opened", md, "")]})),
        ),
        (
            "running",
            with(json!({"state": {"says": "Being worked on", "tone": "run"}})),
        ),
        (
            "planned",
            with(json!({"state": {"says": "Being blueprinted", "tone": "run"}})),
        ),
        ("production", with(json!({"progress": production()}))),
        ("stopped", with(json!({"progress": stopped()}))),
        ("shipped", with(json!({"progress": shipped()}))),
        ("in_line", with(json!({"progress": in_line()}))),
        ("review", with(json!({"progress": review()}))),
        ("hostile", with(json!({"progress": hostile()}))),
        (
            "answers",
            with(json!({"chat": [answer(), failed_answer()]})),
        ),
        (
            "answers_posted",
            with(json!({"chat": [posted_answer(), failed_answer()]})),
        ),
        (
            "answers_running",
            with(
                json!({"chat": [answer(), failed_answer()], "state": {"says": "Being worked on", "tone": "run"}}),
            ),
        ),
        ("locked", locked()),
        (
            "waits",
            with(
                json!({"waits": {"on": [423, 424], "epic": 405, "text": "Part 3 of epic #405. It waits on #423 and #424, and can be assigned to be worked on once they close."}}),
            ),
        ),
        (
            "waits_one",
            with(
                json!({"waits": {"on": [423], "epic": null, "text": "It waits on #423, and can be assigned to be worked on once it closes."}}),
            ),
        ),
        (
            "question",
            with(json!({"question": {"answers": [
                    {"label": "Update this issue", "choice": "update"},
                    {"label": "End this planning session", "choice": "end"},
                ], "why": null}})),
        ),
        (
            "question_barred",
            with(
                json!({"question": {"answers": [{"label": "Yes", "choice": "option:1"}], "why": "Your account is not one this factory takes work from."}}),
            ),
        ),
        ("assistant", assistant()),
        ("attached", attached()),
        ("labels", with(json!({"managed": false, "actions": []}))),
        ("walk", walk(true)),
        ("walk_none", walk(false)),
        ("walk_proposed", {
            let mut v = walk(true);
            v["chat"].as_array_mut().unwrap().push(edit(21, false));
            v
        }),
        ("edits_saved", {
            let mut v = walk(false);
            v["chat"] = json!([edit(21, true), edit(22, false)]);
            v
        }),
        ("partial", with(json!({"partial": true, "progress": null}))),
        (
            "partial_older",
            with(json!({"partial": true, "progress": null, "title": "older"})),
        ),
    ]
}

/// The inside of the page's `<main>`, as the server's template writes it.
fn skeleton() -> String {
    let page = pages::ticket("acme-web", 398, Some("jules"), None);
    let main = page.split("<main ").nth(1).unwrap();
    let inside = main.split_once('>').unwrap().1;
    inside.split("</main>").next().unwrap().trim().to_owned()
}

fn page_fixtures() -> String {
    let parts: serde_json::Map<String, Value> = page_views()
        .into_iter()
        .map(|(name, v)| {
            let p: serde_json::Map<String, Value> = workshop::parts(&v)
                .into_iter()
                .map(|(k, html)| (k.to_owned(), Value::String(html)))
                .collect();
            (name.to_owned(), Value::Object(p))
        })
        .collect();
    format!(
        "// Written by tests/it/ticket_parts.rs from the server's renderer: the\n\
         // page's skeleton and the parts ticket.test.html sends on its stand-in\n\
         // streams. Do not edit; write it again with\n\
         // UPDATE_TICKET_PARTS=1 cargo test -p workshop --test it ticket_parts::\n\
         \"use strict\";\n\nconst SKELETON = {};\n\nconst PARTS = {};\n",
        Value::String(skeleton()),
        serde_json::to_string_pretty(&Value::Object(parts)).unwrap()
    )
}

#[test]
fn the_skeleton_holds_every_part_s_place() {
    let s = skeleton();
    for part in workshop::PARTS {
        assert_eq!(
            s.matches(&format!("data-part=\"{part}\" data-partial"))
                .count(),
            1,
            "{part}: {s}"
        );
    }
    assert!(
        s.contains("<h1>#398</h1>") && s.contains("<h2>Your chat about #398</h2>"),
        "{s}"
    );
    let page = pages::ticket("acme-web", 398, Some("jules"), None);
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
         UPDATE_TICKET_PARTS=1 cargo test -p workshop --test it ticket_parts::"
    );
}

/// A chat item of a kind the page does not know, with typed `blocks` a
/// later plugin draws, is drawn by its `text` (docs/contract.md, "Chat
/// items"): nothing of it is dropped, and its blocks are not read.
#[test]
fn a_chat_item_of_an_unknown_kind_is_drawn_by_its_text() {
    let item = json!({
        "id": 9, "at": 0, "kind": "chart", "who": "jules",
        "text": "Builds per day: 3, 5, 2",
        "blocks": [{"type": "bars", "values": [3, 5, 2]}],
    });
    let v = with(json!({"chat": [item.clone()]}));
    let chat = workshop::parts(&v)
        .into_iter()
        .find(|(name, _)| *name == "chat")
        .unwrap()
        .1;
    assert!(chat.contains("Builds per day: 3, 5, 2"), "{chat}");
    assert!(!chat.contains("bars"), "{chat}");
    // The page's JSON carries the item as it came.
    assert_eq!(v["chat"][0], item);
}
