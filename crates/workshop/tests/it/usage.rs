//! The token panel, drawn from answers of the shape `usage --json` prints:
//! every state of the design's table, what is never shown, and colours.

use serde_json::{Value, json};
use wire::usage::LiveLine;
use workshop::usage::{self, Book, Panel, Usage};

fn fixture() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/usage.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn read(v: &Value) -> Usage {
    usage_read(v).unwrap()
}

/// `v`, the JSON the gate prints, as the workshop reads it.
fn usage_read(v: &Value) -> Result<Usage, String> {
    serde_json::from_value(v.clone())
        .map_err(|e| e.to_string())
        .and_then(Usage::read)
}

/// `v` narrowed to `factory`, as JSON again.
fn narrow(v: &Value, factory: &str) -> Value {
    serde_json::to_value(read(v).narrow(factory).answer()).unwrap()
}

/// `v`, a line of `live --json`, as the workshop reads it.
fn live_read(v: &Value) -> Result<LiveLine, String> {
    usage::read_live(&v.to_string())
}

fn draw(v: &Value, age: i64, failed: bool) -> String {
    let u = read(v);
    let mut book = Book::default();
    usage::keep_colours(&mut book, &u);
    usage::section(&Panel::Read {
        usage: &u,
        book: &book,
        age,
        failed,
        live: None,
    })
}

fn row(at: &str, model: &str, input: u64) -> Value {
    json!({"at": at, "factory": "f", "pool": "main", "model": model, "requests": 1,
           "unknown": 0, "input": input, "output": 0, "cached": 0})
}

/// The value of `name` in one drawn tag.
fn attr<'a>(tag: &'a str, name: &str) -> &'a str {
    let key = format!("{name}=\"");
    let start = tag
        .find(&key)
        .unwrap_or_else(|| panic!("no {name} in {tag}"))
        + key.len();
    let rest = &tag[start..];
    &rest[..rest.find('"').unwrap()]
}

/// One `<rect>` of a bar, as the page gets it.
#[derive(Debug)]
struct Mark {
    class: String,
    x: f64,
    y: f64,
    height: f64,
}

/// The rects of bar `key` in `span`, the hit area first.
fn marks(html: &str, span: &str, key: &str) -> Vec<Mark> {
    let block = &html[html.find(&format!("data-span=\"{span}\"")).unwrap()..];
    let bar = &block[block
        .find(&format!("data-bar=\"{key}\""))
        .unwrap_or_else(|| panic!("no bar {key} in {span}"))..];
    bar[..bar.find("</g>").unwrap()]
        .split("<rect ")
        .skip(1)
        .map(|tag| Mark {
            class: attr(tag, "class").to_owned(),
            x: attr(tag, "x").trim_end_matches('%').parse().unwrap(),
            y: attr(tag, "y").parse().unwrap(),
            height: attr(tag, "height").parse().unwrap(),
        })
        .collect()
}

/// Where bar `key` of `span` stands: the left of its slot, in percent.
fn slot_x(html: &str, span: &str, key: &str) -> f64 {
    let all = marks(html, span, key);
    assert_eq!(all[0].class, "hit", "{all:?}");
    all[0].x
}

/// The `(y, height)` of each rect of hour `key` that shows tokens.
fn heights(html: &str, key: &str) -> Vec<(f64, f64)> {
    marks(html, "hours", key)
        .into_iter()
        .filter(|m| m.class != "hit")
        .map(|m| (m.y, m.height))
        .collect()
}

/// The swatch class the legend of `span` gives `model`.
fn legend_class(html: &str, span: &str, model: &str) -> String {
    let start = html.find(&format!("data-span=\"{span}\"")).unwrap();
    let block = &html[start..];
    let legend = &block[block.find("usage-legend").unwrap()..];
    let legend = &legend[..legend.find("</ul>").unwrap()];
    let at = legend
        .find(&format!("</i>{model}</li>"))
        .unwrap_or_else(|| panic!("{model} not in {legend}"));
    let before = &legend[..at];
    let class = &before[before.rfind("swatch ").unwrap() + 7..];
    class[..class.find('"').unwrap()].to_owned()
}

#[test]
fn no_answer_yet_says_so() {
    let html = usage::section(&Panel::Unread);
    assert!(html.contains("Token use has not been read yet."), "{html}");
    assert!(!html.contains("<svg"));
}

#[test]
fn a_gate_that_cannot_answer_says_not_available() {
    let html = usage::section(&Panel::Unavailable);
    assert!(html.contains("Token use is not available."), "{html}");
    assert!(!html.contains("<svg"));
}

#[test]
fn fresh_numbers_show_their_age_and_no_mark() {
    let html = draw(&fixture(), 12, false);
    assert!(html.contains("Read 12 s ago"), "{html}");
    assert!(!html.contains("The last numbers"), "{html}");
    assert!(!html.contains("not available"), "{html}");
    assert!(!html.contains("incomplete"), "{html}");
    assert!(!html.contains("did not read"), "{html}");
}

#[test]
fn one_failed_read_within_the_age_limit_marks_nothing() {
    let html = draw(&fixture(), 120, true);
    assert!(!html.contains("The last numbers"), "{html}");
}

#[test]
fn old_numbers_are_marked_with_their_age() {
    let html = draw(&fixture(), 121, false);
    assert!(html.contains("The last numbers, read 2 min ago."), "{html}");
    assert!(!html.contains("not available"), "{html}");
    assert!(html.contains("<svg"), "the numbers stay");
}

#[test]
fn a_failing_gate_after_good_reads_says_both() {
    let html = draw(&fixture(), 300, true);
    assert!(html.contains("Token use is not available."), "{html}");
    assert!(html.contains("The last numbers, read 5 min ago."), "{html}");
}

#[test]
fn in_flight_null_is_not_known_and_never_zero() {
    let mut v = fixture();
    v["in_flight"] = Value::Null;
    let html = draw(&v, 3, false);
    assert!(html.contains("In flight: not known"), "{html}");
    assert!(!html.contains("usage-figure\">0<"), "{html}");

    let mut v = fixture();
    v.as_object_mut().unwrap().remove("in_flight");
    assert!(draw(&v, 3, false).contains("In flight: not known"));
}

#[test]
fn in_flight_empty_is_a_real_zero() {
    let mut v = fixture();
    v["in_flight"] = json!([]);
    let html = draw(&v, 3, false);
    assert!(html.contains("usage-figure\">0<"), "{html}");
    assert!(!html.contains("not known"), "{html}");
}

#[test]
fn in_flight_is_added_up_by_model() {
    let html = draw(&fixture(), 3, false);
    assert!(html.contains("usage-figure\">6<"), "{html}");
    assert!(
        html.contains("<span>m</span><span class=\"n\">4</span>"),
        "{html}"
    );
    assert!(
        html.contains("<span>large</span><span class=\"n\">2</span>"),
        "{html}"
    );
}

#[test]
fn the_last_hour_is_a_total_by_model() {
    let html = draw(&fixture(), 3, false);
    let hour = &html[html.find("Tokens, last 60 minutes").unwrap()..];
    let hour = &hour[..hour.find("usage-graph").unwrap()];
    assert!(hour.contains("usage-figure\">8,000<"), "{hour}");
    assert!(
        hour.contains("<span>m</span><span class=\"n\">7,500</span>"),
        "{hour}"
    );
    assert!(
        hour.contains("<span>large</span><span class=\"n\">500</span>"),
        "{hour}"
    );
    assert!(hour.contains("2 requests with unknown usage"), "{hour}");
}

#[test]
fn a_factory_sees_only_its_own_last_hour() {
    let narrowed = narrow(&fixture(), "acme-api");
    let rows = narrowed["last_60m"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["model"], "large");
}

#[test]
fn being_behind_marks_the_numbers_incomplete() {
    let mut v = fixture();
    v["behind_bytes"] = json!(4096);
    let html = draw(&v, 3, false);
    assert!(html.contains("Still catching up"), "{html}");
    assert!(html.contains("incomplete"), "{html}");
    assert!(html.contains("<svg"), "the numbers stay");
}

#[test]
fn lines_that_did_not_read_show_count_and_first_error_escaped() {
    let mut v = fixture();
    v["unreadable"] = json!(3);
    v["first_error"] = json!("line 7: <img src=x onerror=alert(1)>");
    let html = draw(&v, 3, false);
    assert!(html.contains("3 lines did not read"), "{html}");
    assert!(
        html.contains("line 7: &lt;img src=x onerror=alert(1)&gt;"),
        "{html}"
    );
    assert!(!html.contains("<img"), "{html}");
}

#[test]
fn a_first_error_with_no_count_still_shows() {
    let mut v = fixture();
    v["first_error"] = json!("the records file is shorter than the offset");
    let html = draw(&v, 3, false);
    assert!(html.contains("shorter than the offset"), "{html}");
}

#[test]
fn every_slot_of_a_short_history_stays_and_empty_ones_stay_empty() {
    let html = draw(&fixture(), 3, false);
    let hours = &html[html.find("data-span=\"hours\"").unwrap()..];
    let hours = &hours[..hours.find("data-span=\"days\"").unwrap()];
    // 11:00, 12:00 and 18:00 yesterday have rows; 18:00's has no tokens, so
    // it is not a bar.
    assert_eq!(hours.matches("<g class=\"bar\"").count(), 2, "{hours}");
    assert!(!hours.contains("data-bar=\"2026-10-31T18\""), "{hours}");
    // The last slot is the hour in progress, the first 23 hours before it.
    assert!(hours.contains("data-bar=\"2026-11-01T12\""), "{hours}");
    let days = &html[html.find("data-span=\"days\"").unwrap()..];
    assert_eq!(days.matches("<g class=\"bar\"").count(), 2, "{days}");
    assert!(days.contains("data-bar=\"2026-10-31\""), "{days}");
    // Each bar keeps its place in time, so the slots between them stay empty.
    assert_eq!(slot_x(&html, "hours", "2026-11-01T11"), 91.667);
    assert_eq!(slot_x(&html, "hours", "2026-11-01T12"), 95.833);
    assert_eq!(slot_x(&html, "days", "2026-10-31"), 93.333);
    assert_eq!(slot_x(&html, "days", "2026-11-01"), 96.667);
}

#[test]
fn nothing_at_all_is_said_in_words() {
    let mut v = fixture();
    v["hours"] = json!([]);
    v["days"] = json!([]);
    let html = draw(&v, 3, false);
    assert!(html.contains("No requests through the gateway"), "{html}");
    assert_eq!(html.matches("<g class=\"bar\"").count(), 0);
}

#[test]
fn an_empty_span_while_catching_up_says_nothing_is_read_yet() {
    let mut v = fixture();
    v["behind_bytes"] = json!(4096);
    v["hours"] = json!([]);
    v["days"] = json!([]);
    let html = draw(&v, 3, false);
    assert!(
        !html.contains("No requests through the gateway"),
        "the unread records may hold some: {html}"
    );
    assert!(
        html.contains("Nothing read yet for these 24 hours."),
        "{html}"
    );
    assert!(
        html.contains("Nothing read yet for these 30 days."),
        "{html}"
    );
}

#[test]
fn an_empty_rate_while_catching_up_is_not_zero() {
    let mut v = fixture();
    v["behind_bytes"] = json!(4096);
    v["last_5m"] = json!([]);
    v["in_flight"] = json!([{"factory": "f", "pool": "main", "model": "m", "requests": 2}]);
    let html = draw(&v, 3, false);
    let avg = rate_in(second_of(&html), "usage-avg");
    assert!(avg.contains("<b>–</b>"), "{avg}");
    assert!(
        html.contains("<p class=\"usage-noline\">Nothing read yet</p>"),
        "{html}"
    );

    v["behind_bytes"] = json!(0);
    let html = draw(&v, 3, false);
    let avg = rate_in(second_of(&html), "usage-avg");
    assert!(
        avg.contains("<b>0</b><small>t/s</small>"),
        "a real zero: {avg}"
    );
    assert!(!html.contains("Nothing read yet"), "{html}");
}

#[test]
fn what_was_read_still_shows_while_catching_up() {
    let mut v = fixture();
    v["behind_bytes"] = json!(4096);
    let html = draw(&v, 3, false);
    assert!(!html.contains("Nothing read yet"), "{html}");
    assert!(html.contains("<b>2,220</b> tokens"), "{html}");
    assert!(html.contains("usage-figure\">8,000<"), "{html}");
}

#[test]
fn height_is_input_plus_output_with_cached_not_added_again() {
    let html = draw(&fixture(), 3, false);
    let hours = &html[html.find("data-span=\"hours\"").unwrap()..];
    // m (1,200 + 300) + large (500 + 100) + m (100 + 20) + nothing unknown.
    assert!(hours.contains("<b>2,220</b> tokens"), "{hours}");
    assert!(
        hours.contains("1,200 input (800 cached, 67%), 300 output, 9 requests"),
        "{hours}"
    );

    let with = |at: &str, input: u64, output: u64, cached: u64| {
        json!({"at": at, "factory": "f", "pool": "main", "model": "m", "requests": 1,
               "unknown": 0, "input": input, "output": output, "cached": cached})
    };
    let mut v = fixture();
    v["hours"] = json!([
        with("2026-11-01T10", 900, 100, 800),
        with("2026-11-01T11", 900, 100, 0),
        with("2026-11-01T12", 450, 50, 0),
    ]);
    let html = draw(&v, 3, false);
    let cached = heights(&html, "2026-11-01T10");
    let plain = heights(&html, "2026-11-01T11");
    let half = heights(&html, "2026-11-01T12");
    assert_eq!(cached, plain, "cached is part of input");
    let tallest = |bar: &[(f64, f64)]| bar.iter().map(|m| m.1).fold(0.0, f64::max);
    assert_eq!(tallest(&plain), 2.0 * tallest(&half));
}

#[test]
fn unknown_stands_beside_the_total_of_the_span_shown() {
    let html = draw(&fixture(), 3, false);
    let hours = &html[html.find("data-span=\"hours\"").unwrap()..];
    let days = &hours[hours.find("data-span=\"days\"").unwrap()..];
    let hours = &hours[..hours.find("data-span=\"days\"").unwrap()];
    assert!(hours.contains("4 requests with unknown usage"), "{hours}");
    assert!(days.contains("5 requests with unknown usage"), "{days}");

    let mut v = fixture();
    v["hours"] = json!([row("2026-11-01T11", "m", 5)]);
    v["days"] = json!([row("2026-11-01", "m", 5)]);
    v["last_5m"] = json!([]);
    v["last_60m"] = json!([]);
    let html = draw(&v, 3, false);
    assert!(!html.contains("unknown usage"), "{html}");
}

#[test]
fn the_page_says_utc_and_through_the_gateway() {
    let html = draw(&fixture(), 3, false);
    assert!(html.contains("Through the gateway"), "{html}");
    assert!(html.contains("UTC"), "{html}");
}

#[test]
fn names_are_escaped_wherever_they_reach_the_page() {
    let evil = "<script>alert(1)</script>\"'&";
    let mut v = fixture();
    v["in_flight"] = json!([{"factory": "f", "pool": "main", "model": evil, "requests": 1}]);
    v["last_5m"] = json!([row("", evil, 10)]);
    v["hours"] = json!([row("2026-11-01T11", evil, 10)]);
    v["days"] = json!([row("2026-11-01", evil, 10)]);
    let html = draw(&v, 3, false);
    assert!(!html.contains("<script"), "{html}");
    assert!(
        html.contains("&lt;script&gt;alert(1)&lt;/script&gt;&quot;&#39;&amp;"),
        "{html}"
    );
}

#[test]
fn the_panel_uses_no_inline_style_the_page_policy_refuses() {
    let html = draw(&fixture(), 3, false);
    assert!(!html.contains("style="), "{html}");
    assert!(!html.contains("<script"), "{html}");
}

#[test]
fn the_switch_works_with_no_script() {
    let html = draw(&fixture(), 3, false);
    assert!(
        html.contains("type=\"radio\" name=\"usage-span\" value=\"hours\" checked"),
        "{html}"
    );
    assert!(
        html.contains("type=\"radio\" name=\"usage-span\" value=\"days\""),
        "{html}"
    );
    assert!(html.contains("24 hours"), "{html}");
    assert!(html.contains("30 days"), "{html}");
}

#[test]
fn a_model_keeps_its_colour_when_the_ranks_swap() {
    let mut v = fixture();
    v["hours"] = json!([
        row("2026-11-01T11", "a", 100),
        row("2026-11-01T11", "b", 10)
    ]);
    v["days"] = json!([]);
    v["last_5m"] = json!([]);
    v["in_flight"] = json!([]);
    let mut book = Book::default();
    usage::keep_colours(&mut book, &read(&v));
    let draw_now = |v: &Value, book: &mut Book| {
        let u = read(v);
        usage::keep_colours(book, &u);
        usage::section(&Panel::Read {
            usage: &u,
            book,
            age: 3,
            failed: false,
            live: None,
        })
    };
    let before = draw_now(&v, &mut book);

    v["hours"] = json!([
        row("2026-11-01T11", "a", 10),
        row("2026-11-01T11", "b", 100)
    ]);
    let after = draw_now(&v, &mut book);
    assert_eq!(
        legend_class(&before, "hours", "a"),
        legend_class(&after, "hours", "a")
    );
    assert_eq!(
        legend_class(&before, "hours", "b"),
        legend_class(&after, "hours", "b")
    );
    assert_ne!(
        legend_class(&after, "hours", "a"),
        legend_class(&after, "hours", "b")
    );
}

#[test]
fn a_new_model_repaints_nobody() {
    let mut v = fixture();
    let mut book = Book::default();
    usage::keep_colours(&mut book, &read(&v));
    let kept = book.clone();
    v["hours"]
        .as_array_mut()
        .unwrap()
        .push(row("2026-11-01T11", "new", 999_999));
    usage::keep_colours(&mut book, &read(&v));
    for model in ["m", "large"] {
        assert_eq!(usage::slot_of(&book, model), usage::slot_of(&kept, model));
    }
    assert!(usage::slot_of(&book, "new").is_some());
}

#[test]
fn a_model_has_one_colour_on_both_sides_of_the_switch() {
    let mut v = fixture();
    v["hours"] = json!([
        row("2026-11-01T11", "a", 100),
        row("2026-11-01T11", "b", 10)
    ]);
    v["days"] = json!([row("2026-11-01", "b", 500), row("2026-11-01", "a", 10)]);
    let html = draw(&v, 3, false);
    for model in ["a", "b"] {
        assert_eq!(
            legend_class(&html, "hours", model),
            legend_class(&html, "days", model)
        );
    }
}

#[test]
fn past_six_models_the_smallest_are_other() {
    let mut v = fixture();
    let rows: Vec<Value> = (1..=8)
        .map(|n| row("2026-11-01T11", &format!("model-{n}"), n * 100))
        .collect();
    v["hours"] = json!(rows);
    v["days"] = json!([]);
    v["last_5m"] = json!([]);
    v["in_flight"] = json!([]);
    let html = draw(&v, 3, false);
    for n in 3..=8 {
        assert_ne!(legend_class(&html, "hours", &format!("model-{n}")), "m0");
    }
    assert_eq!(legend_class(&html, "hours", "other"), "m0");
    let legend = &html[html.find("usage-legend").unwrap()..];
    let legend = &legend[..legend.find("</ul>").unwrap()];
    assert!(!legend.contains("model-1<"), "{legend}");
    // A bar's detail still names the models folded into other.
    assert!(html.contains("model-1: 100 tokens"), "{html}");
}

#[test]
fn a_full_book_gives_up_a_slot_only_when_its_model_is_gone() {
    let mut v = fixture();
    let rows: Vec<Value> = (1..=6)
        .map(|n| row("2026-11-01T11", &format!("old-{n}"), n * 100))
        .collect();
    v["hours"] = json!(rows);
    v["days"] = json!([]);
    v["last_5m"] = json!([]);
    v["in_flight"] = json!([]);
    let mut book = Book::default();
    usage::keep_colours(&mut book, &read(&v));

    let rows: Vec<Value> = (2..=6)
        .map(|n| row("2026-11-01T11", &format!("old-{n}"), n * 100))
        .chain([row("2026-11-01T11", "fresh", 50)])
        .collect();
    v["hours"] = json!(rows);
    let kept = usage::slot_of(&book, "old-4");
    let freed = usage::slot_of(&book, "old-1");
    usage::keep_colours(&mut book, &read(&v));
    assert_eq!(usage::slot_of(&book, "old-4"), kept);
    assert_eq!(usage::slot_of(&book, "fresh"), freed);
    assert_eq!(usage::slot_of(&book, "old-1"), None);
}

#[test]
fn a_model_with_no_slot_left_folds_into_other_and_is_never_a_wrong_colour() {
    let mut v = fixture();
    let hours: Vec<Value> = (1..=6)
        .map(|n| row("2026-11-01T11", &format!("h-{n}"), n * 100))
        .collect();
    let days: Vec<Value> = (1..=6)
        .map(|n| row("2026-11-01", &format!("d-{n}"), n * 100))
        .collect();
    v["hours"] = json!(hours);
    v["days"] = json!(days);
    v["last_5m"] = json!([]);
    v["in_flight"] = json!([]);
    let html = draw(&v, 3, false);
    assert_eq!(legend_class(&html, "days", "other"), "m0");
    assert_ne!(legend_class(&html, "hours", "h-1"), "m0");
}

#[test]
fn the_unnamed_model_is_worded() {
    let mut v = fixture();
    v["hours"][3]["input"] = json!(5);
    let html = draw(&v, 3, false);
    assert!(html.contains("no model: 5 tokens"), "{html}");
}

/// Nothing in the panel lists an entry with no tokens: not a bar, a legend
/// entry, a tooltip line, a table row or a split. Its requests stay in the
/// span's total, and its unknown ones in the note.
#[test]
fn an_entry_with_no_tokens_is_shown_nowhere() {
    let mut v = fixture();
    // A model that only failed in the last five minutes, and a rate that
    // rounds to nothing.
    v["last_5m"] = json!([
        {"factory": "f", "pool": "main", "model": "m", "requests": 9, "unknown": 0,
         "input": 1200, "output": 300, "cached": 800},
        {"factory": "f", "pool": "main", "model": "-", "requests": 3, "unknown": 3,
         "input": 0, "output": 0, "cached": 0},
        {"factory": "f", "pool": "main", "model": "tiny", "requests": 1, "unknown": 0,
         "input": 1, "output": 0, "cached": 0}
    ]);
    let html = draw(&v, 3, false);
    assert!(!html.contains("no model"), "{html}");
    assert!(!html.contains("<span>tiny</span>"), "{html}");
    assert!(!html.contains("<span class=\"n\">0</span>"), "{html}");
    let hours = &html[html.find("data-span=\"hours\"").unwrap()..];
    // Its requests and unknown ones are still counted.
    assert!(hours.contains("16 requests"), "{hours}");
    assert!(hours.contains("4 requests with unknown usage"), "{hours}");
}

#[test]
fn answers_that_do_not_read_are_refused() {
    let good = fixture();
    let mut bad = good.clone();
    bad["hours"] = json!("many");
    assert!(usage_read(&bad).is_err());
    let mut bad = good.clone();
    bad["at"] = json!("yesterday");
    assert!(usage_read(&bad).is_err());
    let mut bad = good.clone();
    bad["at"] = json!("-262143-01-01T00:00:00Z");
    assert!(usage_read(&bad).is_err());
    let mut bad = good.clone();
    bad["behind_bytes"] = json!(-1);
    assert!(usage_read(&bad).is_err());
    let mut bad = good.clone();
    bad["hours"][0]["at"] = json!("2026-11-01");
    assert!(usage_read(&bad).is_err());
    let mut bad = good.clone();
    bad["days"][0]["at"] = json!("2026-11-01T11");
    assert!(usage_read(&bad).is_err());
    let mut bad = good.clone();
    bad["last_5m"][0].as_object_mut().unwrap().remove("input");
    assert!(usage_read(&bad).is_err());
    assert!(usage_read(&json!([])).is_err());
    assert!(usage_read(&json!({})).is_err());
}

#[test]
fn nonsense_counts_do_not_panic() {
    let mut v = fixture();
    let huge = json!({"at": "2026-11-01T11", "factory": "f", "pool": "main", "model": "m",
                      "requests": u64::MAX, "unknown": u64::MAX, "input": u64::MAX,
                      "output": u64::MAX, "cached": u64::MAX});
    let mut other = huge.clone();
    other["model"] = json!("n");
    v["hours"] = json!([huge, other]);
    assert!(draw(&v, 3, false).contains("<svg"));
}

#[test]
fn tokens_read_short() {
    assert_eq!(usage::compact(0), "0");
    assert_eq!(usage::compact(9_999), "9,999");
    assert_eq!(usage::compact(10_000), "10K");
    assert_eq!(usage::compact(2_500_000), "2.5M");
    assert_eq!(usage::compact(3_000_000_000), "3B");
}

#[test]
fn narrowing_keeps_one_factorys_rows_and_nothing_of_the_others() {
    let mut v = fixture();
    v["first_error"] = json!("line 7: acme-api said something");
    v["unreadable"] = json!(3);
    let n = narrow(&v, "acme-web");
    for key in ["in_flight", "last_5m", "hours", "days"] {
        let rows = n[key].as_array().unwrap();
        assert!(!rows.is_empty(), "{key}");
        assert!(rows.iter().all(|r| r["factory"] == "acme-web"), "{key}");
    }
    let all = n.to_string();
    assert!(!all.contains("acme-api"), "{all}");
    assert!(!all.contains("millwright"), "{all}");
    assert!(n["first_error"].is_null());
    assert_eq!(n["unreadable"], 3);
    assert_eq!(n["at"], v["at"]);
    assert_eq!(n["behind_bytes"], v["behind_bytes"]);
}

#[test]
fn narrowing_keeps_one_factorys_rows_of_by_issue_and_nothing_of_the_others() {
    // `by_issue` narrows with the rest, down to this factory's issues:
    // another factory's tokens under this factory's name would be a number no
    // one spent.
    let n = narrow(&fixture(), "acme-web");
    let by = n["by_issue"].as_object().unwrap();
    assert_eq!(by.keys().collect::<Vec<_>>(), ["acme-web"]);
    let rows = by["acme-web"].as_object().unwrap();
    assert_eq!(rows.keys().collect::<Vec<_>>(), ["31"]);
    assert_eq!(rows["31"]["input"], 1200);
    let all = n.to_string();
    assert!(!all.contains("acme-api"), "{all}");
    assert!(!all.contains("4000"), "another factory's tokens: {all}");
    // A factory the gate gave no rows for keeps no rows, not someone else's.
    assert!(
        narrow(&fixture(), "acme-docs")["by_issue"]
            .as_object()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn narrowing_keeps_not_known_as_not_known() {
    let mut v = fixture();
    v["in_flight"] = Value::Null;
    let n = narrow(&v, "acme-web");
    assert!(n["in_flight"].is_null());
    assert!(read(&n).in_flight.is_none());
}

#[test]
fn narrowing_to_a_factory_with_no_rows_reads_as_empty_not_unknown() {
    let u = read(&narrow(&fixture(), "acme-docs"));
    assert_eq!(u.in_flight.as_ref().map(Vec::len), Some(0));
    assert!(u.last_5m.is_empty() && u.hours.is_empty() && u.days.is_empty());
}

#[test]
fn a_narrowed_answer_draws_the_count_but_not_the_first_error() {
    let mut v = fixture();
    v["first_error"] = json!("the text of a line of acme-api");
    v["unreadable"] = json!(2);
    let html = draw(&narrow(&v, "acme-web"), 5, false);
    assert!(!html.contains("the text of a line"), "{html}");
    assert!(html.contains("2 lines did not read"), "{html}");
}

#[test]
fn a_narrowed_model_keeps_its_landing_colour_and_never_goes_to_other() {
    let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let mut rows: Vec<Value> = names
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let mut r = row("2026-11-01T11", m, 1000 + 10 * i as u64);
            r["factory"] = json!(if i < 7 { "big" } else { "small" });
            r
        })
        .collect();
    // Too small a model to hold a colour on the landing page.
    let mut one = row("2026-11-01T11", "a", 5);
    one["factory"] = json!("small");
    rows.push(one);
    let mut v = fixture();
    v["hours"] = json!(rows);
    v["days"] = json!([]);
    v["last_5m"] = json!([]);
    v["in_flight"] = json!([]);
    let mut book = Book::default();
    usage::keep_colours(&mut book, &read(&v));
    assert!(usage::slot_of(&book, "a").is_none(), "{book:?}");

    let n = read(&narrow(&v, "small"));
    let mut copy = book.clone();
    usage::keep_colours(&mut copy, &n);
    assert!(usage::slot_of(&copy, "a").is_some(), "{copy:?}");
    assert_eq!(usage::slot_of(&copy, "h"), usage::slot_of(&book, "h"));
    let html = usage::section(&Panel::Read {
        usage: &n,
        book: &copy,
        age: 5,
        failed: false,
        live: None,
    });
    assert!(!html.contains(">other<"), "{html}");
}

#[test]
fn local_work_is_said_apart_and_names_its_person_only_in_the_detail() {
    let mut v = fixture();
    let mut theirs = row("2026-11-01T11", "m", 70);
    theirs["person"] = json!("alice");
    v["hours"].as_array_mut().unwrap().push(theirs);
    let html = draw(&v, 3, false);
    let hours = &html[html.find("data-span=\"hours\"").unwrap()..];
    let hours = &hours[..hours.find("data-span=\"days\"").unwrap()];
    let total = &hours[..hours.find("</p>").unwrap()];
    assert!(
        total.contains("Of these, <b>70</b> tokens were local work"),
        "{total}"
    );
    assert!(!total.contains("alice"), "no name in the total: {total}");
    assert!(
        hours.contains("of which local work, alice: 70 tokens"),
        "{hours}"
    );
}

#[test]
fn a_factorys_own_work_says_nothing_of_local_work() {
    let html = draw(&fixture(), 3, false);
    assert!(!html.contains("local work"), "{html}");
    let mut v = fixture();
    let mut own = row("2026-11-01T11", "m", 70);
    own["person"] = json!("-");
    v["hours"].as_array_mut().unwrap().push(own);
    assert!(!draw(&v, 3, false).contains("local work"));
}

#[test]
fn a_persons_name_is_escaped() {
    let mut v = fixture();
    let mut theirs = row("2026-11-01T11", "m", 5);
    theirs["person"] = json!("<b>x</b>");
    v["hours"].as_array_mut().unwrap().push(theirs);
    let html = draw(&v, 3, false);
    assert!(html.contains("&lt;b&gt;x&lt;/b&gt;"), "{html}");
}

#[test]
fn the_cache_share_is_of_input_and_said_per_span_and_model() {
    let html = draw(&fixture(), 3, false);
    let hours = &html[html.find("data-span=\"hours\"").unwrap()..];
    let hours = &hours[..hours.find("data-span=\"days\"").unwrap()];
    // 800 cached of 1,800 input.
    assert!(
        hours.contains("<b>44%</b> of input came from the cache."),
        "{hours}"
    );
    assert!(hours.contains("1,200 input (800 cached, 67%)"), "{hours}");
    // m: 800 of 1,300 input over 10 requests; large: none of 500, over the
    // 2 of its 4 requests whose usage is known.
    let models = &hours[hours.find("usage-models").unwrap()..];
    assert!(models.contains("data-label=\"Hits\">62%<"), "{models}");
    assert!(models.contains("data-label=\"Hits\">0%<"), "{models}");
    assert!(models.contains("data-label=\"Input\">130<"), "{models}");
    assert!(models.contains("data-label=\"Input\">250<"), "{models}");
    // The last 60 minutes: 3,900 of 6,400.
    assert!(html.contains("61% of input from the cache"), "{html}");
}

#[test]
fn speed_is_a_mean_of_requests_and_absent_when_none_was_timed() {
    // No speed in the fixture, as from an older gate: nothing is said.
    let html = draw(&fixture(), 3, false);
    assert!(!html.contains("tokens/s on average"), "{html}");
    assert!(!html.contains("tokens/s a request,"), "{html}");

    let mut v = fixture();
    // Two timed requests at 50 and 250 tokens/s, in thousandths.
    v["hours"][0]["timed"] = json!(2);
    v["hours"][0]["rate_sum"] = json!(300_000);
    v["last_60m"][0]["timed"] = json!(1);
    v["last_60m"][0]["rate_sum"] = json!(1_234_567);
    let html = draw(&v, 3, false);
    let hours = &html[html.find("data-span=\"hours\"").unwrap()..];
    assert!(
        hours.contains("ran at <b>150</b> tokens/s on average."),
        "{hours}"
    );
    assert!(hours.contains(", 150 tokens/s a request"), "{hours}");
    assert!(
        html.contains("61% of input from the cache, 1,235 tokens/s a request</p>"),
        "{html}"
    );
}

fn minute(at: &str, model: &str, input: u64, output: u64) -> Value {
    json!({"at": at, "factory": "f", "pool": "main", "model": model, "requests": 1,
           "unknown": 0, "input": input, "output": output, "cached": 0})
}

/// A line of `live --json`'s seconds: `rows` of (factory, model, tokens a
/// second, the same for each of the 300). Nothing about what is in flight.
fn live(rows: &[(&str, &str, u64)]) -> Value {
    let rows: Vec<Value> = rows
        .iter()
        .map(|(factory, model, n)| {
            json!({"factory": factory, "person": "-", "pool": "main", "model": model,
                   "tokens": vec![*n; wire::usage::LIVE_SECONDS]})
        })
        .collect();
    json!({"at": "2026-11-01T12:00:07Z", "live_at": "2026-11-01T12:00:07Z",
           "seconds": {"end": "2026-11-01T12:00:06Z", "rows": rows}})
}

fn draw_live(v: &Value, line: &Value) -> String {
    let u = read(v);
    let mut book = Book::default();
    usage::keep_colours(&mut book, &u);
    let live = live_read(line).unwrap();
    usage::section(&Panel::Read {
        usage: &u,
        book: &book,
        age: 3,
        failed: false,
        live: Some(&live),
    })
}

/// The graph of tokens per second, as drawn in `html`.
fn second_of(html: &str) -> &str {
    let at = html.find("id=\"usage-second\"").expect(html);
    let rest = &html[at..];
    &rest[..rest.find("Tokens, last 60 minutes").expect(rest)]
}

/// The block of requests in flight, as drawn in `html`.
fn flight_of(html: &str) -> &str {
    let at = html.find("id=\"usage-flight\"").expect(html);
    let rest = &html[at..];
    &rest[..rest.find("id=\"usage-second\"").expect(rest)]
}

/// The figure of `class` in a graph, with its unit.
fn rate_in(block: &str, class: &str) -> String {
    let at = block
        .find(&format!("<div class=\"{class}\">"))
        .unwrap_or_else(|| panic!("no {class} in {block}"));
    let rest = &block[at..];
    rest[..rest.find("</div>").unwrap()].to_owned()
}

#[test]
fn the_row_is_in_flight_and_the_graph_then_the_last_hour() {
    let html = draw(&fixture(), 3, false);
    let nows = &html[html.find("usage-nows").unwrap()..];
    let flight = nows.find("Requests in flight").unwrap();
    let second = nows
        .find("Output tokens per second, last 5 minutes")
        .unwrap();
    let hour = nows
        .find("<div class=\"usage-hour\"><h3>Tokens, last 60 minutes")
        .unwrap();
    assert!(flight < second && second < hour, "{nows}");
}

#[test]
fn the_graph_has_the_line_and_the_mean_with_their_unit() {
    let html = draw_live(&fixture(), &live(&[("f", "m", 30), ("f", "large", 12)]));
    let block = second_of(&html);
    let avg = rate_in(block, "usage-avg");
    assert!(
        avg.contains("<b>42</b><small>t/s</small></p><p class=\"usage-sub\">5-minute average"),
        "{avg}"
    );
    let line = &block[block.find("<polyline").expect(block)..];
    let points = attr(line, "points");
    assert_eq!(
        points.split(' ').count(),
        wire::usage::LIVE_SECONDS,
        "a point a second"
    );
    assert!(block.contains("<span>peak 42</span>"), "{block}");
    assert!(!block.contains("No line"), "{block}");
}

#[test]
fn a_line_is_scaled_to_its_peak() {
    let mut line = live(&[("f", "m", 0)]);
    line["seconds"]["rows"][0]["tokens"][299] = json!(50);
    line["seconds"]["rows"][0]["tokens"][0] = json!(25);
    let html = draw_live(&fixture(), &line);
    let block = second_of(&html);
    let points: Vec<&str> = attr(&block[block.find("<polyline").unwrap()..], "points")
        .split(' ')
        .collect();
    assert_eq!(points[0], "0,41.0", "half the peak is half way up");
    assert_eq!(points[1], "1,80.0", "nothing is the floor");
    assert_eq!(points[299], "299,2.0", "the peak is the top");
}

#[test]
fn without_the_seconds_the_mean_comes_from_the_minutes_and_there_is_no_line() {
    // 310 output tokens over five minutes and seven seconds; the input is
    // not counted.
    let html = draw(&fixture(), 3, false);
    let block = second_of(&html);
    assert!(
        rate_in(block, "usage-avg").contains("<b>1</b><small>t/s</small>"),
        "{block}"
    );
    assert!(!block.contains("<svg"), "{block}");
    assert!(block.contains("No line"), "{block}");
}

#[test]
fn the_rate_now_is_the_requests_in_flight_times_their_speed() {
    // m has 4 in flight at 50 a second a request; large has no speed.
    let mut v = fixture();
    v["last_5m"][0]["timed"] = json!(2);
    v["last_5m"][0]["rate_sum"] = json!(100_000);
    let html = draw(&v, 3, false);
    let now = rate_in(second_of(&html), "usage-now-rate");
    assert!(
        now.contains(
            "<b>200</b><small>t/s</small></p><p class=\"usage-sub\">now, 6 requests in flight"
        ),
        "{now}"
    );
    // With no speed for any model there is no number, not a 0.
    let html = draw(&fixture(), 3, false);
    let now = rate_in(second_of(&html), "usage-now-rate");
    assert!(now.contains("<b>–</b>"), "{now}");
}

#[test]
fn what_is_in_flight_comes_from_the_live_line_when_it_says() {
    let mut line = live(&[("f", "m", 1)]);
    line["in_flight"] = json!([{"factory": "f", "person": "-", "pool": "main", "model": "m",
                                "requests": 9}]);
    let html = draw_live(&fixture(), &line);
    let flight = flight_of(&html);
    assert!(flight.contains("usage-figure\">9<"), "{flight}");
    assert!(
        !flight.contains("large"),
        "the 30-second answer is not used: {flight}"
    );
    assert!(
        rate_in(second_of(&html), "usage-now-rate").contains("now, 9 requests in flight"),
        "{html}"
    );
    // A line that does not say keeps the 30-second answer's.
    let html = draw_live(&fixture(), &live(&[("f", "m", 1)]));
    assert!(flight_of(&html).contains("usage-figure\">6<"), "{html}");
}

#[test]
fn a_live_line_reads_or_says_why_not() {
    const AT: &str = "2026-11-01T12:00:07Z";
    let l = live_read(&json!({"at": AT, "seconds": null})).unwrap();
    assert!(l.seconds.is_none() && l.in_flight.is_none());
    let l = live_read(&json!({"at": AT, "seconds": null, "in_flight": null})).unwrap();
    assert!(l.in_flight.is_none());
    let l = live_read(&json!({"at": AT, "seconds": null, "in_flight": []})).unwrap();
    assert_eq!(l.in_flight.map(|f| f.len()), Some(0), "a real none");
    assert!(live_read(&json!({"at": AT})).is_err(), "no seconds at all");
    assert!(live_read(&json!({"at": AT, "seconds": null, "in_flight": [{"model": 1}]})).is_err());
    let mut short = live(&[("f", "m", 1)]);
    short["seconds"]["rows"][0]["tokens"] = json!([1, 2, 3]);
    assert!(live_read(&short).is_err());
    let mut bad = live(&[("f", "m", 1)]);
    bad["seconds"]["end"] = json!("not a time");
    assert!(live_read(&bad).is_err());
}

#[test]
fn a_factory_sees_only_its_own_live_line() {
    let mut v = live(&[("mine", "m", 3), ("theirs", "m", 5)]);
    v["in_flight"] = json!([
        {"factory": "mine", "pool": "main", "model": "m", "requests": 1},
        {"factory": "theirs", "pool": "main", "model": "m", "requests": 2}
    ]);
    let only = live_read(&v).map(|l| usage::live_of(&l, "mine")).unwrap();
    let rows = only.seconds.unwrap().rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].factory, "mine");
    let flights = only.in_flight.unwrap();
    assert_eq!(flights.len(), 1);
    assert_eq!(flights[0].factory, "mine");
}

#[test]
fn the_live_stream_sends_in_flight_and_the_graph() {
    let u = read(&fixture());
    let book = Book::default();
    let line = live_read(&live(&[("f", "m", 7)])).unwrap();
    let (flight, graph) = usage::live_parts(&Panel::Read {
        usage: &u,
        book: &book,
        age: 3,
        failed: false,
        live: Some(&line),
    })
    .unwrap();
    assert!(
        flight.starts_with("<h3>Requests in flight</h3>"),
        "{flight}"
    );
    assert!(
        graph.starts_with("<h3>Output tokens per second, last 5 minutes</h3>"),
        "{graph}"
    );
    assert!(!graph.contains("last 60 minutes"), "{graph}");
    assert_eq!(usage::live_parts(&Panel::Unread), None);
}

#[test]
fn a_minute_that_is_not_one_is_refused() {
    let mut v = fixture();
    v["minutes"] = json!([minute("2026-11-01T11", "m", 1, 1)]);
    assert!(usage_read(&v).is_err());
}

#[test]
fn a_model_in_flight_has_its_rate_on_its_row_when_a_speed_is_known() {
    // m has 4 in flight; its requests in the last 5 minutes ran at 50 a
    // second on average. large has 2 and no speed known: no rate, not a 0.
    let mut v = fixture();
    v["last_5m"][0]["timed"] = json!(2);
    v["last_5m"][0]["rate_sum"] = json!(100_000);
    let html = draw(&v, 3, false);
    assert!(
        html.contains(
            "<span>m</span><span class=\"n\">4</span><span class=\"rate\">≈ 200 tok/s</span></li>"
        ),
        "{html}"
    );
    assert!(
        html.contains(
            "<span>large</span><span class=\"n\">2</span><span class=\"rate\"></span></li>"
        ),
        "{html}"
    );
    assert!(!html.contains("tokens/s now"), "{html}");

    // With no speed for any model, no column at all.
    let html = draw(&fixture(), 3, false);
    assert!(!html.contains("class=\"rate\""), "{html}");
}

#[test]
fn a_factory_sees_only_its_own_minutes() {
    let mut v = fixture();
    v["minutes"] = json!([
        {"at": "2026-11-01T11:58", "factory": "mine", "pool": "main", "model": "m",
         "requests": 1, "unknown": 0, "input": 1, "output": 1, "cached": 0},
        {"at": "2026-11-01T11:58", "factory": "theirs", "pool": "main", "model": "m",
         "requests": 1, "unknown": 0, "input": 1, "output": 1, "cached": 0}
    ]);
    let narrowed = narrow(&v, "mine");
    let rows = narrowed["minutes"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["factory"], "mine");
}

/// An answer of the gate with `days` as its only rows, for the bridge.
fn days_answer(days: Vec<Value>) -> Usage {
    read(&json!({
        "at": "2026-11-10T12:00:00Z", "behind_bytes": 0, "in_flight": [],
        "last_5m": [], "hours": [], "days": days, "unreadable": 0, "first_error": null
    }))
}

fn day(at: &str, factory: &str, model: &str, counts: [u64; 5]) -> Value {
    let [requests, unknown, input, output, cached] = counts;
    json!({"at": at, "factory": factory, "pool": "main", "model": model,
           "requests": requests, "unknown": unknown, "input": input,
           "output": output, "cached": cached})
}

fn today() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 11, 10).unwrap()
}

#[test]
fn the_bridge_tokens_cover_ten_utc_days_by_day_and_by_model() {
    let u = days_answer(vec![
        // Before the window: not counted anywhere.
        day("2026-10-31", "f", "big", [5, 0, 900, 90, 0]),
        day("2026-11-01", "f", "big", [10, 0, 1000, 100, 800]),
        day("2026-11-01", "f", "small", [4, 0, 200, 20, 0]),
        day("2026-11-10", "f", "small", [2, 0, 300, 30, 100]),
    ]);
    let t = usage::bridge_tokens(&u, today());
    assert_eq!(
        t["days"],
        json!([
            {"date": "2026-11-01", "requests": 14, "input": 1200, "output": 120, "cached": 800},
            {"date": "2026-11-10", "requests": 2, "input": 300, "output": 30, "cached": 100}
        ])
    );
    assert_eq!(
        t["models"],
        json!([
            {"model": "big", "requests": 10, "input": 1000, "output": 100, "cached": 800},
            {"model": "small", "requests": 6, "input": 500, "output": 50, "cached": 100}
        ])
    );
    assert_eq!(t["unknown"], 0);
}

#[test]
fn the_bridge_tokens_leave_out_zero_days_and_models_and_count_unknown() {
    let u = days_answer(vec![
        // Every request unreadable: no tokens, so no day and no model, but
        // its requests are in `unknown`, never shown as zero tokens.
        day("2026-11-05", "f", "lost", [3, 3, 0, 0, 0]),
        day("2026-11-06", "f", "big", [4, 1, 400, 40, 0]),
    ]);
    let t = usage::bridge_tokens(&u, today());
    assert_eq!(t["days"].as_array().unwrap().len(), 1, "{t}");
    assert_eq!(t["days"][0]["date"], "2026-11-06");
    assert_eq!(t["models"].as_array().unwrap().len(), 1, "{t}");
    assert_eq!(t["models"][0]["model"], "big");
    assert_eq!(t["unknown"], 4);
    // Nothing at all: empty lists, which say "no tokens", not a failed read.
    let t = usage::bridge_tokens(&days_answer(vec![]), today());
    assert_eq!(t, json!({"days": [], "models": [], "unknown": 0}));
}

#[test]
fn the_bridge_tokens_keep_to_the_contracts_limits() {
    let mut rows: Vec<Value> = (1..=25u64)
        .map(|i| day("2026-11-09", "f", &format!("m{i:02}"), [1, 0, i, 0, 0]))
        .collect();
    rows.push(day("2026-11-09", "f", &"x".repeat(81), [1, 0, 999, 0, 0]));
    rows.push(day("2026-11-09", "f", "two\nlines", [1, 0, 999, 0, 0]));
    rows.push(day("2026-11-08", "f", "huge", [1, 0, u64::MAX, 0, 0]));
    let t = usage::bridge_tokens(&days_answer(rows), today());
    let models = t["models"].as_array().unwrap();
    assert_eq!(models.len(), usage::BRIDGE_MODELS);
    // The biggest first; a name the dashboard refuses is left out.
    assert_eq!(models[0]["model"], "huge");
    assert_eq!(models[0]["input"], usage::BRIDGE_MAX);
    assert_eq!(models[1]["model"], "m25");
    assert!(
        models
            .iter()
            .all(|m| m["model"] != "two\nlines" && m["model"].as_str().unwrap().len() <= 80)
    );
    for d in t["days"].as_array().unwrap() {
        for k in ["requests", "input", "output", "cached"] {
            assert!(d[k].as_u64().unwrap() <= usage::BRIDGE_MAX, "{d}");
        }
    }
}

#[test]
fn the_bridge_tokens_of_a_narrowed_answer_are_that_factorys_alone() {
    let both = json!({
        "at": "2026-11-10T12:00:00Z", "behind_bytes": 0, "in_flight": [],
        "last_5m": [], "hours": [], "unreadable": 0, "first_error": null,
        "days": [
            day("2026-11-09", "f", "big", [1, 0, 100, 10, 0]),
            day("2026-11-09", "other", "secret", [1, 2, 5000, 10, 0]),
        ]
    });
    let t = usage::bridge_tokens(&read(&narrow(&both, "f")), today());
    assert!(!t.to_string().contains("secret"), "{t}");
    assert_eq!(t["days"][0]["input"], 100);
    assert_eq!(t["unknown"], 0);
}
