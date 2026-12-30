//! What industry draws itself with the Interface's crates, for fixed inputs, held
//! to `tests/fixtures/pages-frozen.json` byte for byte: the parts of a ticket's
//! page, which its stream sends, and the Markdown. A move of the Interface's pin
//! that changes one of them is told here. The pages and the served files are the
//! Interface's, which has frozen them by the same names.
//!
//! The made-up status, token use and activity that other tests draw from stand here
//! too.
//!
//! What no case here reaches: in the Markdown, the depth limit of marks inside marks,
//! since a mark cannot hold itself and there are fewer kinds than the limit, and the
//! link found inside a link's text, since that text ends at the first `]` and a link
//! needs one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Map, Value, json};
use site::markdown::{self, Refs};
use tokio::sync::broadcast;
use workshop::web::App;
use workshop_sync::{Act, Failure, FailureKind, Store};

use crate::support::{FACTORY as WEB, OFF as API};

/// 2026-11-03T12:00:00Z, when everything here is drawn.
pub(crate) const NOW: i64 = 1_793_707_200;
const MIN: i64 = 60;
const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;

/// Text that must never become markup, in every field a person or another
/// program writes.
pub(crate) const BAD: &str = "<img src=x onerror=alert(1)> & \"two\" 'one'";
/// A factory no settings would take, which a status may still name.
pub(crate) const ODD: &str = "odd<b>&\"'";

// --- the fixture ---------------------------------------------------------------

fn file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pages-frozen.json")
}

fn fixture(name: &str) -> Value {
    let path = file().with_file_name(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap()
}

/// The cases as they are drawn, each by a name of its own: its lines, so a change
/// shows in a diff where it is. Joined by "\n" they are the bytes.
#[derive(Default)]
struct Drawn(Map<String, Value>);

impl Drawn {
    fn html(&mut self, name: &str, html: &str) {
        let was = self.0.insert(name.to_owned(), html.split('\n').collect());
        assert!(was.is_none(), "two cases are called {name}");
    }
}

/// Where `got` leaves `want`: the first line apart, from a little before the
/// first character apart.
fn apart(want: &Value, got: &Value) -> String {
    let (Some(w), Some(g)) = (want.as_array(), got.as_array()) else {
        return format!("\n    was {want}\n    is  {got}");
    };
    let at = (0..w.len().max(g.len()))
        .find(|i| w.get(*i) != g.get(*i))
        .unwrap_or(0);
    let line = |v: &[Value]| -> Vec<char> {
        let text = match v.get(at) {
            Some(Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => "<no such line>".to_owned(),
        };
        text.chars().collect()
    };
    let (w, g) = (line(w), line(g));
    let same = w.iter().zip(&g).take_while(|(a, b)| a == b).count();
    let near =
        |l: &[char]| -> String { l.iter().skip(same.saturating_sub(40)).take(120).collect() };
    format!(
        " line {}, character {}\n    was …{}\n    is  …{}",
        at + 1,
        same + 1,
        near(&w),
        near(&g)
    )
}

fn drawn() -> Drawn {
    // A workshop that starts names the code host to what is drawn.
    let dir = testing::TestDir::new("parts-frozen");
    let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
    let _started = App::new(store, broadcast::channel(1).0, Vec::new());
    let mut d = Drawn::default();
    ticket_parts(&mut d);
    markdown_drawn(&mut d);
    d.html("escape", &site::escape(BAD));
    d
}

#[test]
fn every_part_and_the_markdown_are_drawn_as_frozen() {
    let (want, got) = (fixture("pages-frozen.json"), drawn().0);
    let want = want.as_object().unwrap();
    let mut said = Vec::new();
    for (name, want) in want {
        match got.get(name) {
            None => said.push(format!("{name}: gone")),
            Some(got) if got != want => said.push(format!("{name}{}", apart(want, got))),
            Some(_) => {}
        }
    }
    let new = got.keys().filter(|name| !want.contains_key(*name));
    said.extend(new.map(|name| format!("{name}: not in the fixture")));
    let many = said.len();
    assert!(
        said.is_empty(),
        "{many} are not as frozen:\n{}",
        said.join("\n")
    );
}

/// Writes the fixture: `PAGES_FROZEN=write cargo test -p workshop --test it
/// pages_frozen:: -- --ignored`. Only for a change that means to change what
/// a person sees, never for a repin alone, which this is to tell of.
#[test]
#[ignore]
fn dump_the_frozen_pages() {
    if std::env::var("PAGES_FROZEN").as_deref() == Ok("write") {
        let text = serde_json::to_string_pretty(&drawn().0).unwrap();
        std::fs::write(file(), format!("{text}\n")).unwrap();
    }
}

/// The texts that name the adapter take its label, and the rest a fixed
/// word: no line but a comment writes a provider's name in the workshop's
/// files that hold them. The pages' templates and scripts are the
/// Interface's, which holds the same rule over them.
#[test]
fn the_labelled_texts_name_no_provider() {
    let mut named = Vec::new();
    for (file, text) in [
        ("web.rs", include_str!("../../src/web.rs")),
        (
            "web/ticket_port.rs",
            include_str!("../../src/web/ticket_port.rs"),
        ),
        (
            "web/debug_output.rs",
            include_str!("../../src/web/debug_output.rs"),
        ),
        ("ticket_acts.rs", include_str!("../../src/ticket_acts.rs")),
    ] {
        for (n, line) in text.lines().enumerate() {
            if line.contains("GitHub") && !line.trim_start().starts_with("//") {
                named.push(format!("{file}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(named.is_empty(), "{}:\n{}", named.len(), named.join("\n"));
}

/// The platform this test runs on, as the compiler names it.
fn platform() -> String {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());
    let said = std::process::Command::new(rustc)
        .arg("-vV")
        .output()
        .unwrap();
    String::from_utf8_lossy(&said.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .expect("the compiler's host")
        .to_owned()
}

/// The folder of the sources of each of `crates`, as cargo builds them here.
pub(crate) fn sources(crates: &[&str]) -> Vec<PathBuf> {
    let cargo = std::process::Command::new(env!("CARGO"))
        .args(["metadata", "--format-version=1", "--offline", "--locked"])
        // A build fetches the crates of its own platform alone.
        .args(["--filter-platform", &platform()])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        cargo.status.success(),
        "{}",
        String::from_utf8_lossy(&cargo.stderr)
    );
    let cargo: Value = serde_json::from_slice(&cargo.stdout).unwrap();
    cargo["packages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| crates.iter().any(|c| p["name"] == *c))
        .map(|p| Path::new(p["manifest_path"].as_str().unwrap()).with_file_name("src"))
        .collect()
}

// --- what is drawn --------------------------------------------------------------

/// A read that failed twenty seconds before the pages are drawn.
pub(crate) fn failed(kind: FailureKind) -> Failure {
    Failure { kind, at: NOW - 20 }
}

/// Each state of the status, by its name.
pub(crate) fn each_status() -> Vec<(&'static str, Value)> {
    let failing = |name: &str, since: i64| json!({"name": name, "failing_since": since});
    let annex = |name: &str, reachable: Value, fault: Value, list: Value| {
        json!({"name": name, "factories": [], "release": null, "reachable": reachable,
               "view_list_at": list, "fault": fault, "plugins": [], "plugins_fault": null})
    };
    let disk = |holding: bool, stale: bool, host: Value, fs: Value| {
        json!({"host": host, "holding": holding, "why": format!("the pool: {BAD}"),
               "at": NOW, "stale": stale, "fs": fs})
    };
    [
        (
            "no pools, a turn ahead of the clock",
            json!({"at": NOW + 9}),
        ),
        (
            "every part working",
            json!({"liveness": [{"name": "workshop"}]}),
        ),
        (
            "parts failing for seconds, minutes, hours and days",
            json!({"liveness": [failing("a", NOW - 119), failing("b", NOW - 120),
                                failing("c", NOW - 2 * HOUR), failing("d", NOW - 2 * DAY),
                                failing("e", NOW + 60)]}),
        ),
        (
            "annexes, each way to be reached",
            json!({"annexes": [annex("a", json!(true), json!(null), json!(NOW)),
                               annex("b", json!(true), json!("late"), json!(null)),
                               annex("c", json!(false), json!(null), json!(null)),
                               annex("d", json!(null), json!("<b>"), json!(null)),
                               annex("e", json!(null), json!(null), json!(NOW - 3 * DAY))]}),
        ),
        (
            "the line alone, fresh",
            json!({"lines": [line(WEB, NOW - MIN)]}),
        ),
        (
            "a line with a record and a problem",
            json!({"lines": [{"factory": WEB, "record": line(WEB, NOW)["record"],
                              "problem": "half <read>"}]}),
        ),
        (
            "no hold on a host not known",
            json!({"disk": disk(false, false, json!(null), json!(null))}),
        ),
        (
            "a hold, its finding stale",
            json!({"disk": disk(true, true, json!(BAD), json!({"source": "/p",
                "mount": "/mnt/<pool>", "total": 2_199_023_255_552_u64, "free": 900}))}),
        ),
    ]
    .map(|(name, over)| {
        let mut v = json!({"api": 2, "at": NOW, "pools": []});
        for (k, x) in over.as_object().unwrap() {
            v[k] = x.clone();
        }
        (name, v)
    })
    .into()
}

/// An answer of the token use with nothing in it but `over`.
pub(crate) fn blank(over: Value) -> Value {
    let mut v = json!({"at": "2026-11-03T11:59:30Z", "live_at": null, "behind_bytes": 0,
        "in_flight": null, "last_5m": [], "last_60m": [], "minutes": [], "hours": [],
        "days": [], "by_issue": {}, "unreadable": 0, "first_error": null});
    for (k, x) in over.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

/// The ticket page's parts from its JSON.
fn ticket_parts(d: &mut Drawn) {
    for (name, v) in [
        ("everything on it", full_ticket()),
        ("locked and hostile", locked_ticket()),
        (
            "a first view",
            json!({"issue": 7, "title": "T", "partial": true, "assistant": {"on": false}}),
        ),
        (
            "a full view with little on it",
            json!({"issue": 7, "title": "T", "partial": false, "progress": {"stages": []},
                   "assistant": {"on": true}, "actions": [{"kind": "top", "text": "Top", "enabled": true}]}),
        ),
        ("no view at all", json!({})),
        (
            "a question it may not answer, and nothing said",
            json!({"issue": 7, "title": "T", "you": "jules", "assistant": {"on": false},
                   "url": "https://github.com/acme/acme-web/pull/7",
                   "question": {"why": "Only an <admin> may.", "answers": [{"choice": "a", "label": "Yes"}]},
                   "stop": {"answers": [{"choice": "retry", "label": "Retry"}]},
                   "logbook": [{"kind": "hold", "at": NOW, "who": "x", "more": 1,
                                "url": "https://github.com/acme/acme-web/pull/7#discussion_r1"}]}),
        ),
        (
            "locked, with the assistant on",
            json!({"issue": 7, "title": "T", "you": "jules", "lock": "It <runs>.",
                   "assistant": {"on": true},
                   "chat": [{"kind": "assistant", "id": 1, "at": NOW, "text": "a", "html": "<p>a</p>", "may_log": true}]}),
        ),
    ] {
        for (part, html) in workshop::parts(&v) {
            d.html(&format!("ticket's {part}, {name}"), &html);
        }
    }
    // Each colour of the box, under each stage in turn.
    let tones = [
        "idea", "line", "plan", "prod", "review", "ship", "stop", "idle",
    ];
    for (i, tone) in tones.into_iter().enumerate() {
        let stage = json!({"name": "S", "mark": "now", "fact": {"text": ""}});
        let v = json!({"progress": {"stages": vec![stage; 6],
                                    "detail": {"at": i % 6, "tone": tone, "rows": []}}});
        let name = format!("ticket's progress, {tone} under stage {}", i % 6 + 1);
        d.html(&name, &workshop::progress(&v));
    }
    // A stream sends a part again only when its HTML changed.
    let mut sent = workshop::Sent::default();
    let mut v = full_ticket();
    let first = sent.changed(&v);
    v["title"] = json!("Renamed");
    let second = sent.changed(&v);
    for (name, events) in [("first", first), ("after a new title", second)] {
        let names: Vec<&str> = events.iter().map(|e| e.0).collect();
        d.html(&format!("the stream's parts, {name}"), &names.join("\n"));
    }
}

fn markdown_drawn(d: &mut Drawn) {
    for (name, refs) in [
        ("plain", Refs::Plain),
        ("tickets", Refs::Tickets),
        ("unlinked", Refs::Unlinked),
    ] {
        d.html(
            &format!("markdown, {name}"),
            &markdown::render(MARKDOWN, refs),
        );
        d.html(
            &format!("markdown's plain text, {name}"),
            &markdown::text(INLINE, refs),
        );
    }
    let each = |around: &dyn Fn(char) -> String, chars: &str| {
        chars.chars().map(around).collect::<Vec<_>>().join("\n")
    };
    for (name, text) in [
        (
            "what stands before a ticket",
            each(&|c| format!("{c}#7"), " \t([{\"',;:)]}.-/&!?_xé7#"),
        ),
        (
            "what stands after a ticket",
            each(&|c| format!("#7{c}"), " ([{\"',;:)]}.-/&!?_xé7#"),
        ),
        (
            "what ends an address",
            each(
                &|c| format!("https://example.org/a{c} b"),
                ".,;:!?)]'\"}-/&_<>",
            ),
        ),
        ("more forms", MORE_MARKDOWN.to_owned()),
    ] {
        d.html(
            &format!("markdown, {name}"),
            &markdown::render(&text, Refs::Tickets),
        );
    }
    let deep = |mark: &str| {
        let lines = (0..20).map(|i| mark.replace('@', &"  ".repeat(i)) + &format!("level {i}"));
        lines.collect::<Vec<_>>().join("\n")
    };
    let quotes = format!("{} too deep", ">".repeat(40));
    d.html(
        "markdown, past the depth",
        &markdown::render(&format!("{quotes}\n\n{}", deep("@- ")), Refs::Plain),
    );
}

const INLINE: &str = "#1 a#2 (#3), #04 #5x #6-7 #1234567890 \"#8\" #9. é#10 # <b>&\"'";

const MORE_MARKDOWN: &str = "### Three\n#### Four\n##### Five\n   ## Three spaces in\n\n___\n   ***\n\n\
| a |\n|--|\n||\n| b |\n\n||\n|--|\n\n+ plus\n+ more\n\n   > quoted, three in\n\n    > four in is text\n\n   ~~~\n   code\n   ~~~\n\
[a [b](https://example.org/1) c](https://example.org/2) **[in strong](https://example.org/3)**";

const MARKDOWN: &str = "# One #\r\n## Two C#\n###### Six\n####### seven\n#none\n    # indented\n\n\
A line with `co<de`, ``, **strong *em* <b>**, __under__, __a__b c__, snake__case__x, a_b_c, _em_, * no *, *yes*,\n\
~~gone~~, [a **link** https://x.example](https://example.org/?a=1&b=\"2\"), [empty](https://), [js](javascript:alert), []( x\n\
https://example.org/path). http://example.org <https://example.org/a> https://... `open **open\r\
#12 and #0, x#4 (#5) [#6](https://example.org/6)\n\n\
***\n- - -\n--\n\n\
> quoted **text**\n> > twice\n>\n> - in a list\nafter\n\n\
- one\n  goes on\n- two\n  - nested\n  1. numbered inside\n\n- three\n* same list\n\n\
7. seven\n8) eight\n\n1. first\n\n1234567890. no item\n-none\n\n\
```rust\nlet a = \"<b>\";\n\n# no heading\n```\n~~~\ntilde\n~~~\n\
| a | b **c** |\n|:--|--:|\n| 1 | 2 | 3 |\n| <i> |\n|| no table\n\n| a |\nnot a divider\n\n```\nleft open <b>";

// --- what the pages are drawn from ---------------------------------------------

/// A factory's line as its last pass, at `at`, left it.
fn line(factory: &str, at: i64) -> Value {
    json!({"factory": factory, "problem": null, "record": {"factory": factory, "at": at,
        "fresh_for": 1800,
        "queue": {"read_at": at - 60, "slots": {"lanes": 3, "allowed": 2, "busy": 1},
            "counts": {"can_start": 1, "needs_approval": 2, "waits": 3, "stuck": 4, "running": 5},
            "oldest_approval": 1_382_400},
        "shift": {"started": at - HOUR, "minutes": 60, "start_context": 50_000, "peak": 900,
            "last_end": "context"},
        "holds": {"day": "2026-11-03", "count": 350}}})
}

pub(crate) fn full_status() -> Value {
    let factory = |name: &str, over: Value| {
        let mut v = json!({"name": name, "priority": "normal", "tag": "v2.1.0",
            "installed": "v2.1.0", "running": 0, "cycles": null, "plan": null, "why": null,
            "held": 0, "problem": null, "limit_at": null});
        for (k, x) in over.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let alert = |kind: &str, since: i64, link: &str| json!({"kind": kind, "since": since, "text": format!("{kind}: {BAD}"), "link": link});
    let bare =
        json!({"factory": ODD, "at": NOW - HOUR, "fresh_for": 60, "queue": null, "shift": null});
    let (mut undecided, mut quiet) = (line(API, NOW - 60), line("plans", NOW - 60));
    undecided["record"]["queue"]["slots"]["allowed"] = json!(null);
    undecided["record"]["queue"]["oldest_approval"] = json!(null);
    undecided["record"]["shift"]["start_context"] = json!(null);
    undecided["record"]["shift"]["last_end"] = json!(null);
    quiet["record"] = json!(null);
    json!({
        "api": 2,
        "at": NOW - 42,
        "pools": [
            {"name": "main", "ceiling": 4, "max_wait": 86_400, "factories": [
                factory(WEB, json!({"priority": "high", "running": 1, "cycles": 2, "plan": true,
                    "why": format!("given {BAD}"), "alerts": [
                        alert("paused", NOW - 2 * HOUR, "https://acme-web.example.org/?a=1&b=\"2\""),
                        alert("held-by-one", NOW - 10, "http://example.org/plain"),
                        alert("frozen", NOW - 3 * DAY, ""),
                        alert("liveness", NOW - 10 * MIN, "javascript:alert(1)")]})),
                factory(API, json!({"cycles": 1, "plan": false, "why": "held for priority",
                    "installed": "v2.0.0<b>", "held": 600, "problem": format!("status: {BAD}")})),
                factory(ODD, json!({"priority": BAD, "tag": "", "installed": null, "running": 2,
                    "alerts": [alert("frozen", NOW, "https://example.org/")]}))]},
            {"name": "spare<i>", "ceiling": 1, "max_wait": 60, "factories": [
                factory("stuck", json!({"cycles": 0, "plan": true, "why": "given", "held": 5,
                    "stuck": true, "stuck_for": 4_000, "blockers": ["#1 waits", BAD]})),
                factory("stuck-too", json!({"tag": "v<1>", "installed": null, "stuck": true,
                    "stuck_for": 1}))]},
            {"name": "empty", "ceiling": 0, "max_wait": 0, "factories": []}],
        "liveness": [
            {"name": "workshop"},
            {"name": BAD, "factory": WEB, "failing_since": NOW - 600, "why": format!("why {BAD}")}],
        "annexes": [
            {"name": BAD, "factories": [WEB, ODD], "release": "v1<b>", "reachable": false,
             "view_list_at": NOW - 600, "fault": BAD, "plugins": [], "plugins_fault": null}],
        "features": ["archive", BAD],
        "lines": [line(WEB, NOW - 30 * MIN), undecided, quiet,
            {"factory": ODD, "record": bare, "problem": null},
            {"factory": "broken", "record": null, "problem": format!("unreadable: {BAD}")}],
        "disk": {"host": "host-1", "holding": true, "why": "the pool is at 91%", "at": NOW,
            "stale": false, "fs": {"source": "/pool", "mount": "/mnt/pool",
                "total": 1_099_511_627_776_u64, "free": 98_956_046_499_u64}},
    })
}

/// A row of a span: requests, unknown, input, output and cached, and the
/// speeds counted and added up.
pub(crate) fn span(
    at: &str,
    factory: &str,
    model: &str,
    counts: [u64; 5],
    person: &str,
    speed: [u64; 2],
) -> Value {
    let mut v = flow(factory, model, counts, speed);
    v["at"] = json!(at);
    v["person"] = json!(person);
    v["issue"] = json!(null);
    v
}

pub(crate) fn flow(factory: &str, model: &str, counts: [u64; 5], speed: [u64; 2]) -> Value {
    let [requests, unknown, input, output, cached] = counts;
    json!({"factory": factory, "pool": "main", "model": model, "person": "-",
        "requests": requests, "unknown": unknown, "input": input, "output": output,
        "cached": cached, "timed": speed[0], "rate_sum": speed[1]})
}

pub(crate) fn flight(factory: &str, model: &str, requests: u64) -> Value {
    json!({"factory": factory, "pool": "main", "model": model, "person": "-", "requests": requests})
}

/// Nine models, so three share no colour, over both spans, with a person's
/// own work, unknown usage, speeds on both sides of 100 and rows that count
/// nothing.
pub(crate) fn full_usage() -> Value {
    const MODELS: [&str; 9] = [
        "large", "small", BAD, "-", "m-five", "m-six", "m-seven", "m-eight", "m-nine",
    ];
    let mut v = fixture("usage.json");
    v["at"] = json!("2026-11-03T11:59:30Z");
    v["behind_bytes"] = json!(1_234_567);
    v["unreadable"] = json!(1_000);
    v["first_error"] = json!("a line no page may show");
    v["by_issue"] = json!({
        WEB: {"21": {"input": 1_234_567, "output": 300}, "22": {"input": 5, "output": 6}},
        API: {"40": {"input": 0, "output": 0}},
    });
    let each = |f: &dyn Fn(u64, &str) -> Value| -> Vec<Value> {
        MODELS
            .iter()
            .enumerate()
            .map(|(i, m)| f(i as u64, m))
            .collect()
    };
    // A model with a speed in the last minutes, one with it in the hours
    // alone, and one with none.
    v["last_5m"] = json!([
        flow(WEB, "large", [9, 0, 1_200, 30_000, 800], [2, 85_000]),
        flow(API, "m-nine", [2, 1, 90, 10, 0], [1, 120_000])
    ]);
    v["in_flight"] = json!(each(&|i, m| flight(WEB, m, 20 - i)));
    v["last_60m"] = json!(each(&|i, m| flow(
        if i % 2 == 0 { WEB } else { API },
        m,
        [10, i / 8, 9_000 - 900 * i, 100, 50 * i],
        [1, 150_000]
    )));
    let mut hours = each(&|i, m| {
        let (f, who) = [(WEB, "-"), (API, "jules"), (WEB, BAD)][(i % 3) as usize];
        let counts = [3, u64::from(i == 4), 40_000 >> i, 700, 20_000 >> i];
        span("2026-11-03T11", f, m, counts, who, [2, 60_000 + 90_000 * i])
    });
    hours.extend([
        span("2026-11-03T06", WEB, "large", [1, 0, 12, 0, 0], "-", [0, 0]),
        span("2026-11-02T18", WEB, "small", [4, 4, 0, 0, 0], "-", [0, 0]),
        span("2026-11-01T11", WEB, "small", [1, 0, 9, 9, 0], "-", [0, 0]),
    ]);
    v["hours"] = json!(hours);
    v["days"] = json!([
        span(
            "2026-11-03",
            WEB,
            "large",
            [9, 0, 3_000_000_000, 2_500_000, 1],
            "-",
            [0, 0]
        ),
        span(
            "2026-11-02",
            API,
            "small",
            [1, 0, 150_000_000, 5, 0],
            "-",
            [0, 0]
        ),
        span(
            "2026-10-20",
            WEB,
            "large",
            [2, 0, 900_000_000, 7, 0],
            "",
            [0, 0]
        ),
        span("2026-10-05", WEB, "m-six", [1, 0, 1, 1, 0], "-", [0, 0])
    ]);
    v
}

/// More acts than a view holds, one that is no action, one of no ticket, and
/// a why of each length.
pub(crate) fn acts() -> Vec<Act> {
    let act = |seq: i64, at: i64, factory: &str, issue: u64, verb: &str, detail: &str| Act {
        seq,
        at,
        factory: factory.to_owned(),
        issue,
        verb: verb.to_owned(),
        detail: detail.to_owned(),
    };
    let long = "a word ".repeat(30);
    let mut out = vec![
        act(1, NOW - 5, WEB, 7, "plan", "Short."),
        act(2, NOW - 5, WEB, 8, BAD, BAD),
        act(3, NOW - 119, ODD, 9, "hold", &long),
        act(
            4,
            NOW - 120,
            WEB,
            0,
            "retry",
            "\n  First   line\nsecond <line>",
        ),
        act(5, NOW - 2 * HOUR, API, 10, "start", &"x".repeat(161)),
        act(6, NOW - 2 * DAY, WEB, 11, "start", ""),
        act(7, NOW + MIN, WEB, 12, "note", "no action"),
        act(8, i64::MAX, WEB, 13, "start", "a moment past the calendar"),
        act(9, NOW - 5, "gone", 14, "start", &"é".repeat(160)),
    ];
    // The newest of all, and none of them an action.
    let quiet = [
        "note", "check", "checked", "ok", "pass", "idle", "nothing", "Checked", "NOTHING",
    ];
    out.extend(quiet.map(|verb| act(0, NOW - 1, ODD, 15, verb, "no action")));
    out.extend((10..30).map(|i| act(i, NOW - i * HOUR, API, i as u64, "start", "next")));
    out
}

/// A ticket's JSON with each stage, each part of the box, each row of the
/// chat and each entry of the logbook.
fn full_ticket() -> Value {
    let md = |t: &str| markdown::render(t, Refs::Tickets);
    let comment = "https://github.com/acme/acme-web/issues/7#issuecomment-1";
    let stage =
        |name: &str, mark: &str, fact: Value| json!({"name": name, "mark": mark, "fact": fact});
    let file = |kind: &str, size: u64, how: Value| json!({"kind": "file", "at": NOW, "who": "jules", "name": BAD, "file_kind": kind, "size": size, "how": how});
    json!({
        "factory": WEB, "issue": 7, "title": format!("A title {BAD}"), "you": "jules",
        "url": "https://github.com/acme/acme-web/issues/7", "partial": false, "lock": null,
        "state": {"says": "Waits <for> #3", "tone": "go"},
        "waits": {"text": "Waits for #3 & <b>."},
        "progress": {
            "stages": [
                stage("Idea", "done", json!({"text": ""})),
                stage("In line", "todo", json!({"text": "3rd", "ago": NOW - 60})),
                stage("Blueprint", "now", json!({"text": "", "ago": NOW - 60})),
                stage("Production", "stop", json!({"text": "step <4>"})),
                stage("Review", "wait", json!({"text": "", "at": NOW})),
                stage("Shipped", "end", json!(null))],
            "detail": {"at": 2, "tone": "plan", "ask": false, "ticks": {"at": 2, "total": 4}, "rows": [
                [{"kind": "what", "text": BAD}, {"kind": "text", "text": BAD},
                 {"kind": "value", "pre": "in <", "value": BAD, "post": ">"},
                 {"kind": "link", "pre": "by ", "text": "#4", "href": "http://example.org/?a=1&b=2", "post": "."},
                 {"kind": "link", "text": "#6", "href": "https://example.org/?a='1'"},
                 {"kind": "link", "text": "#5", "href": "https://"},
                 {"kind": "issues", "pre": "ahead: ", "issues": [3, 4], "more": 4},
                 {"kind": "issues", "issues": [3], "more": 0}],
                [{"kind": "since", "pre": "for ", "at": NOW - 60}, {"kind": "since"},
                 {"kind": "took", "pre": "took ", "seconds": 60}, {"kind": "took"},
                 {"kind": "tokens", "count": 999}, {"kind": "tokens", "count": 1_000},
                 {"kind": "tokens", "count": 999_999}, {"kind": "tokens", "count": 1_000_000},
                 {"kind": "tokens", "count": 1_499_999}, {"kind": "tokens", "count": 1_500_000}, {"kind": "tokens"},
                 {"kind": "round", "at": 2, "limit": 3}, {"kind": "round", "at": 3, "limit": 3, "stopped": true},
                 {"kind": "round", "at": 1}, {"kind": "round"}, {"kind": "script", "text": "x"}]]}},
        "assistant": {"on": true, "thinking": true},
        "question": {"answers": [{"choice": "a", "label": "Yes <b>"}, {"choice": "b", "label": "No"}]},
        "stop": {"why": "Only an <admin> may.", "answers": [{"choice": "retry", "label": "Retry"}]},
        "actions": [
            {"kind": "start", "text": "Start", "enabled": false, "why": "It <runs>."},
            {"kind": "hold", "text": "Hold", "enabled": true, "why": null},
            {"kind": "plan", "text": "Ask for a blueprint", "enabled": true, "why": ""}],
        "chat": [
            {"kind": "line", "at": NOW - 9, "text": "asked of #3 <b>", "logged": comment},
            {"kind": "line", "at": null, "text": "said"},
            {"kind": "say", "id": 1, "at": NOW, "who": "jules", "text": format!("see #3 {BAD}")},
            {"kind": "say", "id": 2, "at": NOW, "who": "jules<b>", "text": "posted", "logged": comment},
            {"kind": "say", "id": 3, "at": NOW, "who": "jules", "text": "shaped", "shaped": true},
            {"kind": "press", "id": 4, "at": NOW, "who": "jules", "text": "held it"},
            {"kind": "assistant", "id": 5, "at": NOW, "text": "**a**", "html": md("**a** #3"), "may_log": true},
            {"kind": "assistant", "id": 6, "at": NOW, "html": md("b"), "logged": "https://example.org/"},
            {"kind": "assistant", "id": 7, "at": NOW, "html": md("c"), "may_log": false},
            file("image", 1_023, json!("vision")), file("image", 1_024, json!("ocr")),
            file("text", 1_025, json!(null)), file("pdf", 1_048_575, json!(null)),
            file("pdf", 1_048_576, json!(null)), file("pdf", 1_572_864, json!(null)),
            {"kind": "propose", "text": "Hold <it>", "press": {"kind": "hold", "why": BAD}, "enabled": true},
            {"kind": "propose", "text": "Start", "press": {"kind": "start"}, "enabled": false, "why": "It <runs>."},
            {"kind": "edit", "title": BAD, "body": format!("{BAD}\n\nmore"), "shaped_with": ["a <skill>", "b"]},
            {"kind": "edit", "title": "T", "body": "", "saved": true}],
        "logbook": [
            {"kind": "opened", "at": NOW, "who": "jules", "url": "https://github.com/acme/acme-web/issues/7",
             "html": md("What it *asks*."), "more": 1_200},
            {"kind": "hold", "at": NOW, "who": BAD, "url": comment, "html": md(BAD), "more": 0},
            {"kind": "", "at": NOW, "who": "x", "url": "https://example.org/", "more": 3}],
    })
}

/// A ticket being worked on, with words no factory says and links that go
/// nowhere a page may lead.
fn locked_ticket() -> Value {
    let stage = json!({"name": BAD, "mark": "x onclick", "fact": {"text": BAD}});
    json!({
        "issue": 8, "title": BAD, "url": "https://github.com/acme/acme-web/issues/8?x",
        "state": {"says": BAD, "tone": BAD}, "lock": format!("A cycle runs {BAD}"),
        "progress": {"stages": vec![stage; 6], "detail": {"at": null, "tone": "x onclick",
            "ask": true, "ticks": {"at": 5, "total": 4}, "rows": [
                [{"kind": "what", "text": BAD},
                 {"kind": "link", "text": BAD, "href": "javascript:alert(1)"}]]}},
        "assistant": {"on": false},
        "actions": [{"kind": BAD, "text": BAD, "enabled": false}],
        "chat": [{"kind": "say", "id": 1, "at": NOW, "who": "jules", "text": "hi"}],
        "logbook": [{"kind": BAD, "at": null, "who": "x", "url": "javascript:x", "more": 3}],
    })
}
