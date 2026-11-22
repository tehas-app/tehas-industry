//! The ticket page's parts, rendered here from the page's JSON: its head,
//! its progress line, the person's chat and the logbook. The server is the
//! only renderer of them (plan `docs/plans/2026-11-09-refactoring.md`, part
//! 4a): the page's skeleton is the template `ticket.html`, the stream sends
//! each part as HTML in an event named after it, a press answers with them,
//! and the page puts each in place with `Swap.part` (assets/swap.js).
//! [`Sent`] keeps what a stream sent, so a change re-sends only the parts it
//! changed.
//!
//! Every value from GitHub, the factory or a person goes through site's
//! one escape; the Markdown of the logbook and the assistant is the one
//! renderer's
//! (`site::markdown`), which escapes its text itself. A link goes out only to
//! an address of the web, and a link to a ticket of the same factory is the
//! relative `N`, as in the Markdown, so one part serves every site the page
//! is at. Times are left for the page to say against its own clock and
//! time zone: an element marked `data-when` (a moment), `data-took` (a
//! length) or `tk-live` (counting from a moment) holds no text here.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::Value;
use site::escape;
use site::markdown::{self, Refs};

/// The parts the server renders, in the order a stream sends them.
pub const PARTS: [&str; 4] = ["head", "progress", "chat", "logbook"];

/// The stages of the progress line, by place: their colour's key.
const STAGE_KEYS: [&str; 6] = ["idea", "line", "plan", "prod", "review", "ship"];
const MARKS: [&str; 6] = ["todo", "done", "now", "stop", "wait", "end"];
const TONES: [&str; 8] = [
    "idea", "line", "plan", "prod", "review", "ship", "stop", "idle",
];

/// The id of the status box, which its Hide button controls.
const STATUS_ID: &str = "tk-status";

/// Each part of `v`, the page's JSON, as HTML, in the order of [`PARTS`].
pub fn parts(v: &Value) -> [(&'static str, String); 4] {
    [
        ("head", head(v)),
        ("progress", progress(v)),
        ("chat", chat(v)),
        ("logbook", logbook(v)),
    ]
}

/// Each part of `v` by name, as a JSON object: what a press answers with
/// next to the page's JSON, so the page draws the answer as the server
/// rendered it.
pub fn parts_json(v: &Value) -> Value {
    Value::Object(
        parts(v)
            .into_iter()
            .map(|(name, html)| (name.to_owned(), Value::String(html)))
            .collect(),
    )
}

/// What a first view, built from what the workshop held, marks on its
/// parts: the page never puts one in place of a part a full view drew.
fn partial(v: &Value) -> &'static str {
    if v["partial"] == true {
        " data-partial"
    } else {
        ""
    }
}

/// Whether `url` is an issue or a pull request on GitHub, or a comment on
/// one: the only links out of the head and the logbook.
pub fn github_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://github.com/") else {
        return false;
    };
    let (path, anchor) = match rest.split_once('#') {
        Some((p, a)) => (p, Some(a)),
        None => (rest, None),
    };
    let name = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    };
    let anchored = anchor.is_none_or(|a| {
        !a.is_empty()
            && a.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    });
    let p: Vec<&str> = path.split('/').collect();
    anchored
        && p.len() == 4
        && name(p[0])
        && name(p[1])
        && matches!(p[2], "issues" | "pull")
        && !p[3].is_empty()
        && p[3].bytes().all(|b| b.is_ascii_digit())
}

/// Whether `href` is an address of the web, for a link in the status box.
fn web_url(href: &str) -> bool {
    let rest = href
        .strip_prefix("https://")
        .or_else(|| href.strip_prefix("http://"));
    rest.is_some_and(|r| {
        !r.is_empty()
            && !r
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
    })
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

/// A moment, said by the page as a time of day or a date.
fn when(tag: &str, at: &Value, attrs: &str) -> String {
    match at.as_i64() {
        Some(at) => format!("<{tag}{attrs} data-when=\"{at}\"></{tag}>"),
        None => format!("<{tag}{attrs}></{tag}>"),
    }
}

/// The page's head: the number and title, the state, and the way out to
/// GitHub, in a new tab, since the page may be in the wizard's frame and
/// GitHub refuses to be framed.
pub fn head(v: &Value) -> String {
    let n = v["issue"].as_u64().unwrap_or(0);
    let url = text(v, "url");
    let linked = github_url(url);
    let number = if linked {
        format!("<a href=\"{}\" rel=\"noreferrer\">#{n}</a>", escape(url))
    } else {
        format!("#{n}")
    };
    let mut out = format!(
        "<div class=\"tk-head\" data-part=\"head\"{}><h1>{number} {}</h1>",
        partial(v),
        escape(text(v, "title"))
    );
    if v["state"].is_object() {
        let _ = write!(
            out,
            "<span class=\"tk-state\" data-tone=\"{}\">{}</span>",
            escape(text(&v["state"], "tone")),
            escape(text(&v["state"], "says"))
        );
    }
    if linked {
        let _ = write!(
            out,
            "<a class=\"tk-github\" href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">Open on GitHub ↗</a>",
            escape(url)
        );
    }
    out.push_str("</div>");
    out
}

const PROGRESS_LABEL: &str = "Where the ticket is in the factory";

/// The progress line (spec 2026-11-05-ticket-state.md, "The progress
/// line"): each stage a dot with its name and one fact, and the box under
/// the current stage. A first view does not know it yet and holds its
/// place, busy, so nothing moves when it comes; a full view without one
/// leaves an empty, hidden place for a later one.
pub fn progress(v: &Value) -> String {
    let p = &v["progress"];
    let stages = p["stages"]
        .as_array()
        .filter(|s| s.len() == STAGE_KEYS.len());
    let (Some(stages), true) = (stages, p["detail"].is_object()) else {
        return if v["partial"] == true {
            format!(
                "<section class=\"tk-progress tk-pending\" data-part=\"progress\" data-partial aria-label=\"{PROGRESS_LABEL}\" aria-busy=\"true\"></section>"
            )
        } else {
            "<div data-part=\"progress\" hidden></div>".to_owned()
        };
    };
    let detail = &p["detail"];
    let at = detail["at"].as_u64();
    let mut out = format!(
        "<section class=\"tk-progress\" data-part=\"progress\" aria-label=\"{PROGRESS_LABEL}\"><div class=\"tk-top\"><ol class=\"tk-st\">"
    );
    for (i, s) in stages.iter().enumerate() {
        let mark = s["mark"]
            .as_str()
            .filter(|m| MARKS.contains(m))
            .unwrap_or("todo");
        let glyph = match mark {
            "done" => "✓",
            "stop" => "!",
            _ => "",
        };
        let current = if at == Some(i as u64) {
            " aria-current=\"step\""
        } else {
            ""
        };
        let fact = fact(&s["fact"]);
        let _ = write!(
            out,
            "<li class=\"tk-sn tk-m-{mark} tk-c-{}\"{current}><span class=\"tk-dot\" aria-hidden=\"true\">{glyph}</span><b>{}</b><small>{}</small></li>",
            STAGE_KEYS[i],
            escape(text(s, "name")),
            if fact.is_empty() { "&nbsp;" } else { &fact }
        );
    }
    let _ = write!(
        out,
        "</ol><button type=\"button\" class=\"tk-hide\" aria-controls=\"{STATUS_ID}\" aria-expanded=\"false\">Show status</button></div>{}</section>",
        status_box(detail)
    );
    out
}

/// The short fact under a stage: its text, how long ago, or a time.
fn fact(f: &Value) -> String {
    let mut out = escape(text(f, "text"));
    if let Some(ago) = f["ago"].as_i64() {
        if !out.is_empty() {
            out.push_str(", ");
        }
        let _ = write!(
            out,
            "<span class=\"tk-live\" data-kind=\"ago\" data-at=\"{ago}\"></span>"
        );
    }
    if f["at"].is_i64() {
        out.push_str(&when("span", &f["at"], ""));
    }
    out
}

/// The box under the current stage, in its colour.
fn status_box(d: &Value) -> String {
    let tone = d["tone"]
        .as_str()
        .filter(|t| TONES.contains(t))
        .unwrap_or("idle");
    let free = if d["at"].is_u64() { "" } else { " tk-free" };
    let ask = d["ask"] == true;
    let mut out = format!("<div class=\"tk-detail tk-c-{tone}{free}\" id=\"{STATUS_ID}\" hidden>");
    for row in d["rows"].as_array().into_iter().flatten() {
        let class = if ask { "tk-ask" } else { "tk-dl" };
        let _ = write!(out, "<div class=\"{class}\">");
        for p in row.as_array().into_iter().flatten() {
            out.push_str(&part(p, ask));
        }
        out.push_str("</div>");
    }
    let t = &d["ticks"];
    if let (Some(at), Some(total)) = (t["at"].as_u64(), t["total"].as_u64())
        && total > 0
        && (1..=total).contains(&at)
    {
        out.push_str("<div class=\"tk-ticks\" aria-hidden=\"true\">");
        for i in 1..=total {
            out.push_str(segment(i, at, false));
        }
        let _ = write!(
            out,
            "</div><div class=\"tk-usl\">step {at} of {total}</div>"
        );
    }
    out.push_str("</div>");
    out
}

/// One segment of a row of rounds or steps: done, now, stopped, or to come.
fn segment(i: u64, at: u64, stopped: bool) -> &'static str {
    if i < at {
        "<i class=\"d\"></i>"
    } else if i == at && stopped {
        "<i class=\"x\"></i>"
    } else if i == at {
        "<i class=\"n\"></i>"
    } else {
        "<i></i>"
    }
}

/// A number of tokens: 950, 12.4 k, 1.8 M.
fn tokens(n: u64) -> String {
    let short = |x: f64, unit: &str| {
        let s = format!("{x:.1}");
        format!("{} {unit}", s.strip_suffix(".0").unwrap_or(&s))
    };
    if n >= 1_000_000 {
        short(n as f64 / 1e6, "M")
    } else if n >= 1_000 {
        short(n as f64 / 1e3, "k")
    } else {
        n.to_string()
    }
}

/// One part of a row of the box. A kind this does not know is left out.
fn part(p: &Value, ask: bool) -> String {
    let pre = escape(text(p, "pre"));
    let q = |inner: String| format!("<span class=\"tk-q\">{inner}</span>");
    match text(p, "kind") {
        "what" if ask => format!("<b>{}</b>", escape(text(p, "text"))),
        "what" => format!("<span class=\"tk-what\">{}</span>", escape(text(p, "text"))),
        "text" => q(escape(text(p, "text"))),
        "value" => q(format!(
            "{pre}<b>{}</b>{}",
            escape(text(p, "value")),
            escape(text(p, "post"))
        )),
        "link" => {
            let href = text(p, "href");
            let label = escape(text(p, "text"));
            let a = if web_url(href) {
                format!(
                    "<a href=\"{}\" rel=\"noreferrer\">{label}</a>",
                    escape(href)
                )
            } else {
                format!("<span>{label}</span>")
            };
            q(format!("{pre}{a}{}", escape(text(p, "post"))))
        }
        "issues" => {
            let links: Vec<String> = p["issues"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .map(|n| format!("<a href=\"{n}\">#{n}</a>"))
                .collect();
            let more = match p["more"].as_u64() {
                Some(m) if m > 0 => format!(" and {m} more"),
                _ => String::new(),
            };
            q(format!("{pre}{}{more}", links.join(", ")))
        }
        "since" => match p["at"].as_i64() {
            Some(at) => q(format!(
                "{pre}<b class=\"tk-live\" data-kind=\"since\" data-at=\"{at}\"></b>"
            )),
            None => String::new(),
        },
        "took" => match p["seconds"].as_i64() {
            Some(s) => q(format!("{pre}<b data-took=\"{s}\"></b>")),
            None => String::new(),
        },
        "tokens" => match p["count"].as_u64() {
            Some(n) => q(format!("tokens <b>{}</b>", tokens(n))),
            None => String::new(),
        },
        "round" => {
            let Some(at) = p["at"].as_u64() else {
                return String::new();
            };
            let limit = p["limit"].as_u64();
            let of = limit.map(|l| format!(" of {l}")).unwrap_or_default();
            let mut out = format!("round <b>{at}{of}</b>");
            // One segment per round, only when the limit is known.
            if let Some(limit) = limit {
                out.push_str("<span class=\"tk-rounds\" aria-hidden=\"true\">");
                for i in 1..=limit {
                    out.push_str(segment(i, at, p["stopped"] == true));
                }
                out.push_str("</span>");
            }
            q(out)
        }
        _ => String::new(),
    }
}

// ---- the chat ----
//
// The person's own chat about the ticket, with everything it may show: the
// forms for Hold, Withdraw and "Change it" and the dock's opening after
// filing are here, hidden, and the page shows the one the person opened
// (ticket.js). A button says what it does in data attributes the page
// reads: `data-press` the press as JSON, `data-open` the form it opens,
// `data-close` closes it, `data-send` sends the message, `data-save` saves
// a proposed change, `data-log` opens "Add to logbook" on a row.

/// The words the dock's chat opens with after filing, and its buttons.
const ASK_PLAN: &str = "Ask for a blueprint";
const CHANGE: &str = "Change it";
const WITHDRAW: &str = "Withdraw";

/// A button's `disabled` and `title` from whether it may be pressed and why
/// not.
fn barred(enabled: bool, why: &Value) -> String {
    let mut out = String::new();
    if !enabled {
        out.push_str(" disabled");
    }
    if let Some(why) = why.as_str().filter(|w| !w.is_empty()) {
        let _ = write!(out, " title=\"{}\"", escape(why));
    }
    out
}

/// Whether the workshop offers `what` of Withdraw and "Change it".
fn offered(v: &Value, what: &str) -> bool {
    v["walk"][what] == true
}

/// Plain text of the chat, escaped, its `#N` links to tickets.
fn linked(text: &str) -> String {
    markdown::text(text, Refs::Tickets)
}

/// The person's chat about the ticket: its banners, its thread and the
/// place to write.
pub fn chat(v: &Value) -> String {
    let n = v["issue"].as_u64().unwrap_or(0);
    let mut out = format!(
        "<section class=\"tk-pane tk-chat\" data-part=\"chat\"{} aria-label=\"Your chat\"><div class=\"tk-ph\"><h2>Your chat about #{n}</h2><span>only you see this</span></div>",
        partial(v)
    );
    if let Some(lock) = v["lock"].as_str() {
        let _ = write!(
            out,
            "<div class=\"tk-banner lock\" role=\"status\"><b>Being worked on. </b>{} You can still talk here.</div>",
            escape(lock)
        );
    }
    if let Some(waits) = v["waits"]["text"].as_str() {
        let _ = write!(
            out,
            "<div class=\"tk-banner waits\" role=\"status\"><b>Waits. </b>{}</div>",
            linked(&format!("{waits} The logbook stays open."))
        );
    }
    out.push_str(&thread(v, n));
    out.push_str(&compose(v, n));
    out.push_str("</section>");
    out
}

fn actions(v: &Value) -> &[Value] {
    v["actions"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn thread(v: &Value, n: u64) -> String {
    let rows = v["chat"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let mut out = String::from("<div class=\"tk-thread\" aria-live=\"polite\">");
    out.push_str(&opening(v, n));
    if rows.is_empty() && !v["question"].is_object() {
        let ask = if v["assistant"]["on"] == true {
            " Ask the assistant anything about it."
        } else {
            ""
        };
        let _ = write!(
            out,
            "<p class=\"tk-empty\">Only you see this chat.{ask} Write a note, then press \"Add to logbook\" on it to post it to #{n} as you.</p>"
        );
    }
    for row in rows {
        out.push_str(&match text(row, "kind") {
            "line" => {
                let logged = if row["logged"].is_string() {
                    " · in the logbook"
                } else {
                    ""
                };
                format!(
                    "<div class=\"tk-ev\">{}{logged} · {}</div>",
                    linked(text(row, "text")),
                    when("span", &row["at"], "")
                )
            }
            "assistant" => reply(row, v),
            "file" => attached(row),
            "propose" => proposed(row),
            "edit" => edited(row, v, n),
            _ => bubble(row, v),
        });
    }
    if v["assistant"]["thinking"] == true {
        out.push_str("<div class=\"tk-thinking\" role=\"status\"><span class=\"dots\" aria-hidden=\"true\"><i></i><i></i><i></i></span><span>The assistant is reading the ticket…</span></div>");
    }
    // A question's or a stop's answers as buttons, each pressing the answer
    // press of its choice's word as the person signed in, all greyed out
    // with the view's reason when it gives one.
    for (block, asks) in [
        ("question", "A question waits for an answer."),
        ("stop", "The factory stopped and asks what to do."),
    ] {
        let q = &v[block];
        if !q.is_object() {
            continue;
        }
        let why = &q["why"];
        let barred_by = why.as_str().is_some();
        let _ = write!(
            out,
            "<div class=\"tk-question\"><p>{asks}</p><div class=\"tk-choices\">"
        );
        for a in q["answers"].as_array().into_iter().flatten() {
            let press =
                serde_json::json!({"issue": v["issue"], "choice": a["choice"], "by": v["you"]});
            let _ = write!(
                out,
                "<button class=\"tk-choice\" type=\"button\" data-press=\"{}\"{}>{}</button>",
                escape(&press.to_string()),
                if barred_by { " disabled" } else { "" },
                escape(text(a, "label"))
            );
        }
        let _ = write!(
            out,
            "</div><div class=\"tk-note\">{}</div></div>",
            escape(
                why.as_str()
                    .unwrap_or("Pressing sends the answer to the factory as you.")
            )
        );
    }
    out.push_str("</div>");
    out
}

/// What the dock says first after the wizard filed the ticket: what it is
/// now, and the next steps it offers. Hidden: the page shows it when the
/// wizard says it filed the ticket.
fn opening(v: &Value, n: u64) -> String {
    let mut buttons = String::new();
    if let Some(plan) = actions(v).iter().find(|a| a["kind"] == "plan") {
        let _ = write!(
            buttons,
            "<button class=\"tk-choice\" type=\"button\" data-press=\"{}\"{}>{ASK_PLAN}</button>",
            escape("{\"kind\":\"plan\"}"),
            barred(plan["enabled"] == true, &plan["why"])
        );
    }
    if offered(v, "may_change") {
        let _ = write!(
            buttons,
            "<button class=\"tk-choice\" type=\"button\" data-open=\"change\">{CHANGE}</button>"
        );
    }
    if offered(v, "may_withdraw") {
        let _ = write!(
            buttons,
            "<button class=\"tk-choice\" type=\"button\" data-open=\"withdraw\">{WITHDRAW}</button>"
        );
    }
    let choices = if buttons.is_empty() {
        String::new()
    } else {
        format!("<div class=\"tk-choices\">{buttons}</div>")
    };
    format!(
        "<div class=\"tk-msg them tk-opening\" hidden><p>Filed as #{n}. Nothing is being worked on yet.</p>{choices}</div>"
    )
}

/// Where a row went in the logbook, linked when GitHub gave its address.
fn filed(logged: &str, who: &str) -> String {
    let says = format!("In the logbook as {}", escape(who));
    if github_url(logged) {
        format!(
            "<span class=\"tk-filed\"><a href=\"{}\" rel=\"noreferrer\">{says}</a></span>",
            escape(logged)
        )
    } else {
        format!("<span class=\"tk-filed\">{says}</span>")
    }
}

/// Why an answer a plugin shaped has no "Add to logbook": on GitHub its
/// links would be live, and the logbook is read by everyone.
pub const SHAPED_NO_LOG: &str = "Shaped by a plugin, so it stays in this chat";

/// "Add to logbook" on a row: its id, and its text for the dialog to edit.
/// It is shut while the work runs. An answer a plugin shaped has none, and
/// says why where the button would be.
fn log_button(row: &Value, v: &Value) -> String {
    if row["shaped"] == true {
        return format!("<span class=\"tk-nolog\">{SHAPED_NO_LOG}</span>");
    }
    let mine = if row["kind"] == "say" {
        " data-mine"
    } else {
        ""
    };
    let lock = v["lock"].as_str();
    format!(
        "<button class=\"tk-log\" type=\"button\" data-log=\"{}\"{mine} data-text=\"{}\"{} title=\"{}\">Add to logbook</button>",
        row["id"].as_i64().unwrap_or(0),
        escape(text(row, "text")),
        if lock.is_some() { " disabled" } else { "" },
        escape(lock.unwrap_or("Read and edit it, then post it to the ticket on GitHub as you"))
    )
}

/// A person's message or press, as they wrote it.
fn bubble(row: &Value, v: &Value) -> String {
    let mut meta = when("span", &row["at"], "");
    if let Some(logged) = row["logged"].as_str() {
        meta.push_str(&filed(logged, text(row, "who")));
    } else if row["kind"] == "say" {
        meta.push_str(&log_button(row, v));
    }
    format!(
        "<div class=\"tk-msg me\"><div class=\"tk-who\">{}</div><p>{}</p><div class=\"tk-meta\">{meta}</div></div>",
        escape(text(row, "who")),
        linked(text(row, "text"))
    )
}

/// A file the person attached: a chip with its name, kind, size and how an
/// image was read. Its text is for the assistant and is not shown.
fn attached(row: &Value) -> String {
    let how = match row["how"].as_str() {
        Some("vision") => " · described by the vision model",
        Some("ocr") => " · text read by OCR",
        _ => "",
    };
    format!(
        "<div class=\"tk-msg me tk-file\"><div class=\"tk-who\">{}</div><p class=\"tk-chip\"><b>{}</b> <span>{} · {}{how}</span></p><div class=\"tk-meta\">{} · for the assistant only</div></div>",
        escape(text(row, "who")),
        escape(text(row, "name")),
        escape(text(row, "file_kind")),
        size(row["size"].as_u64().unwrap_or(0)),
        when("span", &row["at"], "")
    )
}

/// A file's size in plain units.
pub fn size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// The assistant's answer, its Markdown as the one renderer wrote it.
fn reply(row: &Value, v: &Value) -> String {
    let mut meta = when("span", &row["at"], "");
    if let Some(logged) = row["logged"].as_str() {
        meta.push_str(&filed(logged, text(v, "you")));
    } else if row["may_log"] == true {
        meta.push_str(&log_button(row, v));
    }
    // The one Markdown renderer's, which escaped every run of text.
    format!(
        "<div class=\"tk-msg them\"><div class=\"tk-who\">Assistant</div><div class=\"md tk-md\">{}</div><div class=\"tk-meta\">{meta}</div></div>",
        text(row, "html")
    )
}

/// A press the assistant proposed, as a button that sends the same press a
/// quick action would; the server checks it the same way.
fn proposed(row: &Value) -> String {
    let why = row["why"].as_str();
    format!(
        "<div class=\"tk-propose\"><button type=\"button\" class=\"tk-choice\" data-press=\"{}\"{}>{}</button><div class=\"tk-note\">{}</div></div>",
        escape(&row["press"].to_string()),
        barred(row["enabled"] == true, &row["why"]),
        escape(text(row, "text")),
        escape(
            why.unwrap_or("Proposed by the assistant. Pressing writes it in the logbook as you.")
        )
    )
}

/// A new title and text the assistant proposed, shown whole. Only the press
/// on "Save to GitHub" saves it, and the server saves this row's text,
/// never text the page sends.
fn edited(row: &Value, v: &Value, n: u64) -> String {
    let body = text(row, "body");
    let mut out = format!(
        "<div class=\"tk-msg them tk-edit\"><div class=\"tk-who\">Proposed change{}</div><p class=\"tk-edit-title\"><b>{}</b></p><p class=\"tk-edit-body\">{}</p>",
        escape(&shaped_with(row)),
        escape(text(row, "title")),
        escape(if body.is_empty() { "(no text)" } else { body })
    );
    if row["saved"] == true {
        out.push_str("<div class=\"tk-note\">Saved to GitHub.</div></div>");
        return out;
    }
    let may = offered(v, "may_change");
    let note = if may {
        format!("Pressing saves this title and text to #{n} as you.")
    } else {
        "It cannot be changed now.".to_owned()
    };
    let _ = write!(
        out,
        "<button type=\"button\" class=\"tk-choice\" data-save=\"{}\"{}>Save to GitHub</button><div class=\"tk-note\">{note}</div></div>",
        row["id"].as_i64().unwrap_or(0),
        if may {
            ""
        } else {
            " disabled title=\"It cannot be changed now.\""
        }
    );
    out
}

/// " · Shaped with <labels>" when plugin skills shaped a proposed change.
fn shaped_with(row: &Value) -> String {
    let labels: Vec<&str> = row["shaped_with"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if labels.is_empty() {
        String::new()
    } else {
        format!(" · Shaped with {}", labels.join(", "))
    }
}

/// The place to write: the quick actions, the forms they open, the box and
/// what the page says about them.
fn compose(v: &Value, n: u64) -> String {
    let may_change = offered(v, "may_change");
    let may_withdraw = offered(v, "may_withdraw");
    let actions = actions(v);
    let mut out = String::from("<div class=\"tk-compose\">");
    if !actions.is_empty() || may_change || may_withdraw {
        let _ = write!(
            out,
            "<div class=\"tk-quick\" role=\"toolbar\" aria-label=\"Actions on #{n}\">"
        );
        if may_change {
            let _ = write!(
                out,
                "<button type=\"button\" data-kind=\"change\" data-open=\"change\">{CHANGE}</button>"
            );
        }
        if may_withdraw {
            let _ = write!(
                out,
                "<button type=\"button\" data-kind=\"withdraw\" data-open=\"withdraw\">{WITHDRAW}</button>"
            );
        }
        for a in actions {
            let kind = text(a, "kind");
            let does = if kind == "hold" {
                " data-open=\"hold\"".to_owned()
            } else {
                format!(
                    " data-press=\"{}\"",
                    escape(&serde_json::json!({ "kind": kind }).to_string())
                )
            };
            let _ = write!(
                out,
                "<button type=\"button\" data-kind=\"{}\"{does}{}>{}</button>",
                escape(kind),
                barred(a["enabled"] == true, &a["why"]),
                escape(text(a, "text"))
            );
        }
        out.push_str("</div>");
    }
    if may_withdraw {
        let _ = write!(
            out,
            "<form class=\"tk-reason tk-walk\" data-form=\"withdraw\" hidden><p class=\"tk-note\">This closes #{n} as not planned, with your reason as a comment from you.</p><input type=\"text\" maxlength=\"300\" required placeholder=\"Why withdraw it?\" aria-label=\"Why withdraw it?\"><button type=\"submit\">{WITHDRAW}</button><button type=\"button\" class=\"quiet\" data-close>Not now</button></form>"
        );
    }
    if may_change {
        out.push_str("<div class=\"tk-changing\" data-form=\"change\" role=\"status\" hidden><span>Say what to change. The assistant shows you the new title and text, and nothing is saved until you press \"Save to GitHub\".</span><button type=\"button\" class=\"quiet\" data-close>Not now</button></div>");
    }
    if actions.iter().any(|a| a["kind"] == "hold") {
        out.push_str("<form class=\"tk-reason\" data-form=\"hold\" hidden><input type=\"text\" maxlength=\"300\" placeholder=\"Why is it held?\" aria-label=\"Why is it held?\"><button type=\"submit\">Hold</button><button type=\"button\" class=\"quiet\" data-close>Not now</button></form>");
    }
    let asks = format!("Message about #{n}");
    let change = if may_change {
        format!(" data-change=\"What should change in #{n}?\"")
    } else {
        String::new()
    };
    // Files are read for the assistant, so the box takes them only when
    // it answers here. The page lists the chosen ones in `.tk-files`.
    let attach = if v["assistant"]["on"] == true {
        format!(
            "<input type=\"file\" class=\"tk-file-input\" multiple hidden accept=\"{}\" data-max=\"{}\" data-count=\"{}\" data-total=\"{}\"><button type=\"button\" class=\"tk-attach\" data-attach title=\"Attach files: text, PDF, Office, OpenDocument or images\" aria-label=\"Attach files\">Attach</button>",
            crate::attach::ACCEPT.join(","),
            crate::attach::FILE_MAX,
            crate::attach::FILES_MAX,
            crate::attach::FILES_TOTAL
        )
    } else {
        String::new()
    };
    let _ = write!(
        out,
        "<ul class=\"tk-files\" aria-label=\"Files to send\" hidden></ul><div class=\"tk-row\">{attach}<textarea rows=\"1\" placeholder=\"{asks}\" aria-label=\"{asks}\" data-ask=\"{asks}\"{change}></textarea><button type=\"button\" data-send>Send</button></div><div class=\"tk-said\" role=\"alert\" hidden></div>"
    );
    let hint = if v["lock"].is_string() {
        "Locked while the work runs: logging opens again when it stops.".to_owned()
    } else {
        format!(
            "Messages stay in the chat. Press \"Add to logbook\" on one to post it to #{n} as you.{}",
            if v["assistant"]["on"] == true {
                " Attached files are read for the assistant and never go to the logbook."
            } else {
                ""
            }
        )
    };
    let _ = write!(out, "<div class=\"tk-hint\">{}</div></div>", escape(&hint));
    out
}

/// The logbook: the issue and its comments on GitHub, read only. It says
/// how many entries it has, for the switch that shows it on a phone.
pub fn logbook(v: &Value) -> String {
    let entries = v["logbook"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let mut out = format!(
        "<section class=\"tk-pane tk-logbook\" data-part=\"logbook\"{} data-count=\"{}\" aria-label=\"Logbook\"><div class=\"tk-ph\"><h2>Logbook</h2><span>the record on GitHub · read only</span></div><ul class=\"tk-book\">",
        partial(v),
        entries.len()
    );
    for e in entries {
        let kind = text(e, "kind");
        let what = match kind {
            "opened" => " opened the issue".to_owned(),
            "" => String::new(),
            k => format!(" <span class=\"tk-kind\">{}</span>", escape(k)),
        };
        let url = text(e, "url");
        let at = if github_url(url) {
            when(
                "a",
                &e["at"],
                &format!(" href=\"{}\" rel=\"noreferrer\"", escape(url)),
            )
        } else {
            when("span", &e["at"], "")
        };
        let _ = write!(
            out,
            "<li><div class=\"tk-line1\"><span><b>{}</b>{what}</span>{at}</div>",
            escape(text(e, "who"))
        );
        if let Some(html) = e["html"].as_str() {
            // The one Markdown renderer's, which escaped every run of text.
            let _ = write!(out, "<div class=\"md tk-md\">{html}</div>");
        }
        // A long entry is cut on the server; say so, and where the rest is.
        let more = e["more"].as_u64().unwrap_or(0);
        if more > 0 {
            let rest = format!("{more} more characters on GitHub");
            if github_url(url) {
                let _ = write!(
                    out,
                    "<div class=\"tk-more\"><a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{rest} ↗</a></div>",
                    escape(url)
                );
            } else {
                let _ = write!(out, "<div class=\"tk-more\">{rest}</div>");
            }
        }
        out.push_str("</li>");
    }
    out.push_str("</ul><div class=\"tk-ro\">A reference: every entry is a comment on GitHub. Entries come from the chat, one press each.</div></section>");
    out
}

/// What one stream sent last: each part's HTML, so the next view sends
/// only the parts it changed.
#[derive(Debug, Default)]
pub struct Sent {
    last: BTreeMap<&'static str, String>,
}

impl Sent {
    /// The events that bring the page from what was sent to `v`: each part
    /// whose HTML changed, as a JSON string named after it. Nothing when
    /// nothing changed.
    pub fn changed(&mut self, v: &Value) -> Vec<(&'static str, Value)> {
        let mut out = Vec::new();
        for (name, html) in parts(v) {
            if self.last.get(name) != Some(&html) {
                self.last.insert(name, html.clone());
                out.push((name, Value::String(html)));
            }
        }
        out
    }
}
