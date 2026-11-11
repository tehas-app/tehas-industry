//! The ticket page's parts, rendered here from the page's JSON: its head,
//! its progress line and its logbook. The server is the only renderer of
//! them (plan `docs/plans/2026-11-09-refactoring.md`, part 4a): the page's
//! skeleton is the template `ticket.html`, the stream sends each part as
//! HTML in an event named after it, and the page puts it in place with
//! `Swap.part` (assets/swap.js). [`Sent`] keeps what a stream sent, so a
//! change re-sends only the parts it changed.
//!
//! Every value from GitHub, the factory or a person goes through web-kit's
//! one escape; the logbook's Markdown is the one renderer's
//! (src/markdown.rs), which escapes its text itself. A link goes out only to
//! an address of the web, and a link to a ticket of the same factory is the
//! relative `N`, as in the Markdown, so one part serves every site the page
//! is at. Times are left for the page to say against its own clock and
//! time zone: an element marked `data-when` (a moment), `data-took` (a
//! length) or `tk-live` (counting from a moment) holds no text here.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::Value;
use web_kit::escape;

/// The parts the server renders, in the order a stream sends them.
pub const PARTS: [&str; 3] = ["head", "progress", "logbook"];

/// The stages of the progress line, by place: their colour's key.
const STAGE_KEYS: [&str; 6] = ["proto", "line", "plan", "prod", "review", "ship"];
const MARKS: [&str; 7] = ["todo", "done", "now", "stop", "wait", "skip", "end"];
const TONES: [&str; 8] = [
    "proto", "line", "plan", "prod", "review", "ship", "stop", "idle",
];

/// The id of the status box, which its Hide button controls.
const STATUS_ID: &str = "tk-status";

/// Each part of `v`, the page's JSON, as HTML, in the order of [`PARTS`].
pub fn parts(v: &Value) -> [(&'static str, String); 3] {
    [
        ("head", head(v)),
        ("progress", progress(v)),
        ("logbook", logbook(v)),
    ]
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
        "</ol><button type=\"button\" class=\"tk-hide\" aria-controls=\"{STATUS_ID}\" aria-expanded=\"true\">Hide status</button></div>{}</section>",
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
    let mut out = format!("<div class=\"tk-detail tk-c-{tone}{free}\" id=\"{STATUS_ID}\">");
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
        kind @ ("since" | "ago") => match p["at"].as_i64() {
            Some(at) => q(format!(
                "{pre}<b class=\"tk-live\" data-kind=\"{kind}\" data-at=\"{at}\"></b>"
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
        out.push_str("</li>");
    }
    out.push_str("</ul><div class=\"tk-ro\">A reference: every entry is a comment on GitHub. Entries come from the chat, one press each.</div></section>");
    out
}

/// What one stream sent last: each part's HTML and the page's JSON, so the
/// next view sends only what changed.
#[derive(Debug, Default)]
pub struct Sent {
    last: BTreeMap<&'static str, String>,
}

impl Sent {
    /// The events that bring the page from what was sent to `v`: each part
    /// whose HTML changed, as a JSON string named after it, then `ticket`,
    /// the JSON the page still draws its chat from, when that changed. The
    /// JSON leaves out what the parts show.
    pub fn changed(&mut self, v: &Value) -> Vec<(&'static str, Value)> {
        let mut out = Vec::new();
        for (name, html) in parts(v) {
            if self.last.get(name) != Some(&html) {
                self.last.insert(name, html.clone());
                out.push((name, Value::String(html)));
            }
        }
        let mut rest = v.clone();
        if let Some(o) = rest.as_object_mut() {
            o.remove("progress");
            o.remove("logbook");
        }
        let json = rest.to_string();
        if self.last.get("ticket") != Some(&json) {
            self.last.insert("ticket", json);
            out.push(("ticket", rest));
        }
        out
    }
}
