//! The Achievements panel, drawn: the tabs, the head line of each, the two
//! groups of cards, the medals, and what a card never shows. The rules of the
//! cards themselves belong to `achievements::cards`; these tests start from a
//! built `Cards` and check what the page gets. The moment is a parameter, so
//! nothing here reads a clock.

use std::collections::{BTreeMap, BTreeSet};

use foreman::achievements::{
    self, Card, Cards, Factory, GROUP_MAX, Kept, MIN_ACTIVE_SECONDS, Mark, Panel, Rate, Tokens,
};
use serde_json::{Value, json};

const WEB: &str = "acme-web";
const API: &str = "acme-api";
/// The moment the fixture is drawn at: 2026-11-03T12:00:00Z.
const NOW: &str = "2026-11-03T12:00:00Z";

fn at(text: &str) -> i64 {
    achievements::time(text).expect("a time the panel reads")
}

fn now() -> i64 {
    at(NOW)
}

fn fixture() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/achievements-panel.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// What the fixture gave: closed issues and history lines by factory, the
/// gate's tokens by factory and issue, and the moment the page is drawn. Named
/// so the four parts are spoken of once.
struct Reads {
    issues: BTreeMap<String, Vec<Value>>,
    /// The history lines each factory answered with, `Vec::new()` for one that
    /// said it has none at all.
    answered: BTreeMap<String, Vec<Value>>,
    tokens: BTreeMap<String, achievements::IssueTokens>,
    at: i64,
}

/// The fixture's reads, as `cards` takes them, with the moment it is drawn.
fn reads() -> Reads {
    reads_from(&fixture())
}

/// `f`, the shape of the fixture, as `cards` takes them.
fn reads_from(f: &Value) -> Reads {
    let issues = object(&f["issues"], |v| {
        v.as_array()
            .unwrap_or_else(|| panic!("a factory's issues are a list: {v}"))
            .clone()
    });
    // A factory whose history answered `null` is kept in `answered` with no
    // lines, and left out of `lines`: the two are not the same read, and the
    // panel says "no history" for one and "no lines" for the other.
    let answered = object(&f["lines"], |v| match v.as_array() {
        Some(runs) => runs.clone(),
        None => {
            assert!(v.is_null(), "a factory's lines are a list or null: {v}");
            Vec::new()
        }
    });
    let tokens = object(&f["tokens"], |v| {
        achievements::read_tokens(v).expect("the fixture's by_issue reads")
    });
    Reads {
        issues,
        answered,
        tokens,
        at: at(f["now"].as_str().unwrap()),
    }
}

fn object<T>(v: &Value, f: impl Fn(&Value) -> T) -> BTreeMap<String, T> {
    v.as_object()
        .expect("an object")
        .iter()
        .map(|(k, v)| (k.clone(), f(v)))
        .collect()
}

/// The fixture's cards: acme-web with its history, acme-api with none.
fn fixture_cards() -> Cards {
    let Reads {
        issues,
        answered,
        tokens,
        at,
    } = reads();
    let lines: BTreeMap<String, achievements::History> = answered
        .iter()
        .filter(|(f, _)| fixture()["lines"][f.as_str()].is_array())
        .map(|(f, runs)| (f.clone(), Some(runs.as_slice()) as achievements::History))
        .collect();
    achievements::cards(&issues, &lines, &tokens, at)
}

/// The fixture's reads as the page keeps them, both having worked.
fn fixture_kept() -> Kept {
    let Reads {
        issues,
        answered,
        at,
        ..
    } = reads();
    let mut kept = Kept::default();
    for (factory, nodes) in &issues {
        kept.set_closed(factory, nodes.clone(), at);
    }
    for (factory, runs) in &answered {
        let none = fixture()["lines"][factory.as_str()].is_null();
        kept.set_history(factory, runs.clone(), none, at);
    }
    kept
}

/// The landing page's panel of the fixture's cards.
fn landing(cards: &Cards, kept: &Kept) -> String {
    let repos = BTreeMap::from([(WEB.to_owned(), "acme/web".to_owned())]);
    achievements::section(&Panel::Read {
        cards,
        kept,
        repos: &repos,
        factories: &[WEB.to_owned(), API.to_owned()],
        tabs: true,
        now: now(),
    })
}

/// A factory's own panel: one factory, no tabs.
fn factory_page(cards: &Cards, kept: &Kept, name: &str) -> String {
    achievements::section(&Panel::Read {
        cards,
        kept,
        repos: &BTreeMap::new(),
        factories: &[name.to_owned()],
        tabs: false,
        now: now(),
    })
}

/// The card of a kept read whose closed-issue read has since broken: the state
/// the page keeps its last cards in, which is when `failed` marks a card. The
/// kept read is a day old and the failure the minute since it was tried again,
/// so the card is older than the failure and is drawn as one.
fn stale() -> String {
    let mut stale = Kept::default();
    stale.set_closed(WEB, vec![closed(1)], now() - 86_400);
    stale.closed_failed(WEB, "the socket closed".to_owned(), now() - 600);
    let mut c = card(1, WEB);
    c.closed_at = now() - 86_400;
    landing(&cards_of(vec![c]), &stale)
}

/// `v` of the fixture's reads: the cards, and the page that keeps them, both
/// reads of every factory having worked.
fn drawn_with(v: &Value) -> String {
    let Reads {
        issues,
        answered,
        tokens,
        at,
    } = reads_from(v);
    let lines: BTreeMap<String, achievements::History> = answered
        .iter()
        .filter(|(f, _)| v["lines"][f.as_str()].is_array())
        .map(|(f, runs)| (f.clone(), Some(runs.as_slice()) as achievements::History))
        .collect();
    let cards = achievements::cards(&issues, &lines, &tokens, at);
    let mut kept = Kept::default();
    for (factory, nodes) in &issues {
        kept.set_closed(factory, nodes.clone(), at);
    }
    for (factory, runs) in &answered {
        let none = v["lines"][factory.as_str()].is_null();
        kept.set_history(factory, runs.clone(), none, at);
    }
    landing(&cards, &kept)
}

/// A card of the tests' own, with the least that draws a line.
fn card(issue: u64, factory: &str) -> Card {
    Card {
        factory: factory.to_owned(),
        issue,
        title: format!("Ticket {issue}"),
        description: String::new(),
        cut: false,
        closed_at: now() - 3_600,
        epic: false,
        parts: Vec::new(),
        parts_done: 0,
        hours: Some(1.0),
        seconds: Some(3_600),
        rate: None,
        success: None,
        mark: Mark::None,
        tokens: None,
        tokens_missing: 0,
    }
}

fn card_of(i: u64) -> Card {
    card(i, WEB)
}

fn cards_of(list: Vec<Card>) -> Cards {
    let mut cards = Cards::default();
    for c in list {
        if c.epic {
            cards.epics.push(c);
        } else {
            cards.tickets.push(c);
        }
    }
    cards
}

fn drawn(cards: Cards) -> String {
    landing(&cards, &Kept::default())
}

// --- the section and its tabs -------------------------------------------------

#[test]
fn the_panel_is_a_section_the_menu_picks_up() {
    let html = landing(&fixture_cards(), &fixture_kept());
    assert!(
        html.starts_with("<section class=\"panel achievements\" id=\"achievements\">"),
        "{html}"
    );
    assert!(html.contains("<h2>Achievements</h2>"), "{html}");
    assert!(html.ends_with("</section>\n"), "{html}");
    // `pages::tabs` reads the id off the section's first tag and the name off
    // its first <h2>, which is the panel-head's.
    let tag = &html[..html.find('>').unwrap()];
    assert!(tag.contains("id=\"achievements\""), "{tag}");
    assert!(
        html.contains("id=\"achievements\"><div class=\"panel-head\"><h2>Achievements"),
        "{html}"
    );
}

#[test]
fn the_tabs_are_all_checked_then_each_factory() {
    let html = landing(&fixture_cards(), &fixture_kept());
    assert!(
        html.contains("<input type=\"radio\" name=\"achievements\" value=\"\" checked>All"),
        "{html}"
    );
    assert!(
        html.contains("<input type=\"radio\" name=\"achievements\" value=\"acme-web\">acme-web"),
        "{html}"
    );
    assert!(html.contains("value=\"acme-api\">acme-api"), "{html}");
    for tab in ["", WEB, API] {
        assert!(
            html.contains(&format!("data-tab=\"{tab}\"")),
            "{tab}: {html}"
        );
    }
}

#[test]
fn every_tab_holds_its_own_cards_so_the_page_works_with_no_script() {
    let html = landing(&fixture_cards(), &fixture_kept());
    // The script only hides tabs; the drawing puts every one of them in the
    // page, each under its own heading.
    assert!(html.contains("<h3>acme-web</h3>"), "{html}");
    assert!(html.contains("<h3>acme-api</h3>"), "{html}");
    // The All tab holds both factories' cards, so a card of web is drawn twice.
    assert_eq!(html.matches("Cart totals").count(), 2, "{html}");
    assert_eq!(html.matches("Checkout rework").count(), 2, "{html}");
}

#[test]
fn a_factorys_page_has_its_own_panel_and_no_tabs() {
    let (cards, kept) = (fixture_cards(), fixture_kept());
    let html = factory_page(&cards, &kept, WEB);
    assert!(!html.contains("name=\"achievements\""), "{html}");
    assert!(!html.contains("<h3>"), "{html}");
    assert!(html.contains("Cart totals"), "{html}");
    assert!(!html.contains("alert(1)"), "{html}");
    // A factory's own tab never names its factory on a card.
    assert!(!html.contains("ach-factory"), "{html}");

    let api = factory_page(&cards, &kept, API);
    assert!(api.contains("alert"), "its own title: {api}");
    assert!(!api.contains("Cart totals"), "{api}");
}

#[test]
fn the_all_tab_names_the_factory_and_a_factory_tab_does_not() {
    let html = landing(&fixture_cards(), &fixture_kept());
    assert!(
        html.contains("<span class=\"ach-factory\">acme-api</span>"),
        "{html}"
    );
    // One per card of the All tab: the epic and the two tickets of acme-web,
    // and the one of acme-api. A factory's own tab draws none.
    assert_eq!(html.matches("ach-factory").count(), 4, "{html}");
    assert!(
        !factory_page(&fixture_cards(), &fixture_kept(), WEB).contains("ach-factory"),
        "{html}"
    );
}

// --- the head line ------------------------------------------------------------

#[test]
fn the_head_counts_epics_tickets_hours_tokens_and_success() {
    let html = landing(&fixture_cards(), &fixture_kept());
    let all = tab_html(&html, "");
    // Two epics (20 for web) and the tickets of both factories: 21, 22 and 7.
    assert!(
        all.contains("<b>1</b> epics and <b>3</b> tickets finished"),
        "{all}"
    );
    // web's four named runs: 1.5 h + 0.5 h + 1.0 h + 0.333 h of the plan.
    assert!(all.contains("<b>3.3</b> active hours"), "{all}");
    assert!(
        all.contains("<b>1,500</b> tokens for the 7 days (300 output, 1,200 input)"),
        "{all}"
    );
    // Three cycles: two went through (both parks on a merge, and the close).
    assert!(all.contains("<b>67%</b> of cycles went through"), "{all}");
}

#[test]
fn a_head_never_holds_hours_and_no_history_together() {
    // The three history fields of a `Head` move together, and only the
    // constructors make a head. The page draws hours when `hours` is Some and
    // the "no history" sentence when `no_history` is true, so a head holding
    // both would draw hours and disclaim them on the same line. The fixture has
    // a factory with history and one without, so both sides of the coupling are
    // seen; the All tab is added, which is a third constructor.
    let cards = fixture_cards();
    assert!(cards.heads.len() >= 2, "a factory with and without history");
    for head in &cards.heads {
        if head.no_history() {
            assert!(head.hours.is_none(), "no history says no hours: {head:?}");
            assert!(
                head.unreadable().is_none(),
                "no history is not a count of unreadable lines: {head:?}"
            );
        } else {
            assert!(head.hours.is_some(), "a history gives hours: {head:?}");
            assert!(
                head.unreadable().is_some(),
                "a history counts its unreadable lines: {head:?}"
            );
        }
    }
}

#[test]
fn a_factory_with_no_history_says_so_in_place_of_hours_and_success() {
    let html = landing(&fixture_cards(), &fixture_kept());
    let api = tab_html(&html, API);
    assert!(api.contains("acme-api has no history"), "{api}");
    assert!(api.contains("are not known, and are not 0"), "{api}");
    assert!(!api.contains("active hours"), "{api}");
    assert!(!api.contains("went through"), "{api}");
    // It still counts what closed: the panel is not empty for it.
    assert!(
        api.contains("<b>0</b> epics and <b>1</b> ticket finished"),
        "{api}"
    );
}

#[test]
fn a_line_of_a_flow_the_panel_cannot_name_is_said_and_counts_nothing() {
    let html = landing(&fixture_cards(), &fixture_kept());
    let web = tab_html(&html, WEB);
    assert!(
        web.contains("could not read <b>1</b> of its history lines"),
        "{web}"
    );
}

#[test]
fn a_factory_the_page_has_never_read_says_so() {
    let cards = cards_of(vec![card(1, API)]);
    let mut kept = Kept::default();
    kept.set_closed(WEB, vec![], now());
    // The tab exists but the read holds nothing of it.
    let repos = BTreeMap::new();
    let html = achievements::section(&Panel::Read {
        cards: &cards,
        kept: &kept,
        repos: &repos,
        factories: &["stranger".to_owned()],
        tabs: true,
        now: now(),
    });
    assert!(html.contains("stranger has not been read yet"), "{html}");
}

// --- the groups ---------------------------------------------------------------

#[test]
fn epics_come_first_then_tickets_each_with_its_own_heading_and_count() {
    let html = landing(&fixture_cards(), &fixture_kept());
    let web = tab_html(&html, WEB);
    let at = |needle: &str| {
        web.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {web}"))
    };
    assert!(at("Epics") < at("Tickets"), "{web}");
    assert!(
        at("<h4 class=\"ach-group\">Epics") < at("Checkout rework"),
        "{web}"
    );
    assert!(
        web.contains("<h4 class=\"ach-group\">Epics <span class=\"ach-count\">1</span>"),
        "{web}"
    );
    assert!(
        web.contains("<h4 class=\"ach-group\">Tickets <span class=\"ach-count\">2</span>"),
        "{web}"
    );
}

#[test]
fn a_group_with_none_says_so() {
    let cards = cards_of(vec![card(1, WEB)]);
    let html = drawn(cards);
    assert!(
        html.contains("No epics finished in the last 7 days."),
        "{html}"
    );
    // acme-api has no card: its tab says so of both groups.
    assert_eq!(
        html.matches("No epics finished in the last 7 days.")
            .count(),
        3,
        "{html}"
    );
    assert_eq!(
        html.matches("No tickets finished in the last 7 days.")
            .count(),
        1,
        "{html}"
    );
    // An empty group names no count: zero of nothing is not a count of cards.
    assert!(
        !html.contains("<h4 class=\"ach-group\">Epics <span"),
        "{html}"
    );
}

#[test]
fn a_group_shows_at_most_twenty_four_then_names_the_rest() {
    let many: Vec<Card> = (1..=GROUP_MAX as u64 + 9).map(card_of).collect();
    let html = drawn(cards_of(many));
    // GROUP_MAX in the All tab and GROUP_MAX again in web's own tab: the cap is
    // one group of one tab, not one per page.
    // Every card here is acme-web's, so its own tab draws the group again and
    // acme-api's draws nothing: the cap is one group of one tab, not one page.
    assert_eq!(
        html.matches("<li class=\"ach-card").count(),
        GROUP_MAX * 2,
        "{html}"
    );
    assert_eq!(html.matches("and 9 more tickets").count(), 2, "{html}");
    // The count names all of them, not the 24 drawn.
    assert_eq!(
        html.matches("<span class=\"ach-count\">33</span>").count(),
        2,
        "{html}"
    );
}

#[test]
fn exactly_the_most_a_group_holds_names_no_rest() {
    let many: Vec<Card> = (1..=GROUP_MAX as u64).map(|i| card(i, WEB)).collect();
    let html = drawn(cards_of(many));
    assert!(!html.contains("more tickets"), "{html}");
}

// --- a card -------------------------------------------------------------------

#[test]
fn an_epic_names_its_parts_done_of_all_its_parts() {
    let mut epic = card(20, WEB);
    epic.epic = true;
    epic.parts = vec![21, 22];
    epic.parts_done = 1;
    let html = drawn(cards_of(vec![epic]));
    assert!(html.contains("epic, 1 of 2 parts"), "{html}");
    assert!(html.contains("class=\"ach-card is-epic\""), "{html}");
}

#[test]
fn the_title_links_to_the_issue_only_when_the_settings_name_the_repository() {
    let html = landing(&fixture_cards(), &fixture_kept());
    assert!(
        html.contains("<a class=\"ach-issue\" href=\"https://github.com/acme/web/issues/21\""),
        "{html}"
    );
    // acme-api has no repository in the settings: the number stands alone.
    assert!(
        html.contains("<span class=\"ach-issue\">#7</span>"),
        "{html}"
    );
}

#[test]
fn every_value_of_a_card_is_escaped() {
    let mut c = card(1, WEB);
    c.title = "<script>alert(1)</script>".to_owned();
    c.description = "a \"quoted\" <b>body</b>".to_owned();
    let html = drawn(cards_of(vec![c]));
    for never in ["<script>", "<b>body</b>", "alert(1)</script>"] {
        assert!(!html.contains(never), "{never}: {html}");
    }
    assert!(html.contains("&lt;script&gt;"), "{html}");
    assert!(html.contains("&lt;b&gt;body&lt;/b&gt;"), "{html}");
}

#[test]
fn a_markdown_body_reaches_the_card_as_prose_and_a_link_keeps_its_text() {
    let html = landing(&fixture_cards(), &fixture_kept());
    // acme-api's body is one paragraph with a link: the words, not the target.
    let api = tab_html(&html, API);
    assert!(
        api.contains("Said &quot;plainly&quot;, with a link and nothing else."),
        "{api}"
    );
    assert!(!api.contains("example.org"), "{api}");
    // A body that is only a heading and a list of parts holds no prose.
    assert!(
        !tab_html(&html, WEB).contains("More words nobody reads"),
        "{html}"
    );
}

#[test]
fn a_cut_description_carries_the_whole_in_the_title_attribute() {
    let mut c = card(1, WEB);
    c.description = "one two three".to_owned();
    c.cut = true;
    let html = drawn(cards_of(vec![c.clone()]));
    assert!(html.contains(" title=\"one two three\""), "{html}");
    c.cut = false;
    let plain = drawn(cards_of(vec![c]));
    assert!(!plain.contains("title=\"one two three\""), "{plain}");
}

#[test]
fn hours_are_one_decimal_and_the_lines_and_hours_stand_under_the_rate() {
    let mut c = card(1, WEB);
    c.seconds = Some(3 * 3_600 + 30 * 60);
    c.hours = Some(3.5);
    c.rate = Some(Rate {
        parts_per_day: None,
        throughput: Some(420.0),
        lines: Some(1_260),
        seconds: 3 * 3_600 + 30 * 60,
    });
    let html = drawn(cards_of(vec![c]));
    assert!(
        html.contains("<dt>Active</dt><dd><b>3.5 h</b></dd>"),
        "{html}"
    );
    assert!(html.contains("<b>420</b> lines/h"), "{html}");
    assert!(html.contains("1,260 lines in 3.5 h"), "{html}");
}

#[test]
fn a_rate_below_ten_reads_with_one_decimal() {
    let mut c = card(1, WEB);
    c.rate = Some(Rate {
        parts_per_day: None,
        throughput: Some(9.4),
        lines: Some(28),
        seconds: 3_600,
    });
    let html = drawn(cards_of(vec![c]));
    assert!(html.contains("<b>9.4</b> lines/h"), "{html}");
}

#[test]
fn an_epic_rates_its_parts_per_active_day() {
    let mut epic = card(20, WEB);
    epic.epic = true;
    epic.parts = vec![21, 22];
    epic.parts_done = 2;
    epic.seconds = Some(2 * 86_400);
    epic.hours = Some(48.0);
    epic.rate = Some(Rate {
        parts_per_day: Some(1.0),
        throughput: Some(10.0),
        lines: None,
        seconds: 2 * 86_400,
    });
    let html = drawn(cards_of(vec![epic]));
    assert!(html.contains("<b>1.0</b> parts/day"), "{html}");
    assert!(html.contains("2 of 2 parts in 48.0 h"), "{html}");
}

#[test]
fn below_six_minutes_of_active_time_no_rate_is_shown() {
    let mut c = card(1, WEB);
    c.seconds = Some(MIN_ACTIVE_SECONDS - 1);
    c.rate = None; // the rule leaves it out; the drawing must too
    let html = drawn(cards_of(vec![c]));
    assert!(!html.contains("Throughput"), "{html}");
}

#[test]
fn a_card_with_no_history_shows_no_hours_and_no_rate() {
    let mut c = card(1, WEB);
    c.hours = None;
    c.seconds = None;
    c.rate = None;
    let html = drawn(cards_of(vec![c]));
    assert!(!html.contains("Active"), "{html}");
    assert!(!html.contains("0.0 h"), "{html}");
}

#[test]
fn the_medal_carries_its_word_so_it_does_not_rest_on_colour() {
    for (mark, word, class) in [
        (Mark::Gold, "Gold", "ach-gold"),
        (Mark::Silver, "Silver", "ach-silver"),
        (Mark::Bronze, "Bronze", "ach-bronze"),
    ] {
        let mut c = card(1, WEB);
        c.success = Some(50);
        c.mark = mark;
        let html = drawn(cards_of(vec![c]));
        assert!(
            html.contains(&format!("class=\"ach-mark {class}\"")),
            "{html}"
        );
        assert!(
            html.contains(&format!(
                "<span class=\"ach-mark {class}\"><i aria-hidden=\"true\"></i>{word}</span>"
            )),
            "{html}"
        );
        assert!(html.contains("<b>50%</b>"), "{html}");
    }
    // No mark: the percent alone, with no word beside it.
    let mut c = card(1, WEB);
    c.success = Some(20);
    c.mark = Mark::None;
    let html = drawn(cards_of(vec![c]));
    assert!(
        html.contains("ach-mark ach-none-mark\"><i aria-hidden=\"true\"></i></span>"),
        "{html}"
    );
}

#[test]
fn tokens_are_shown_only_when_they_are_recorded() {
    let mut c = card(1, WEB);
    let html = drawn(cards_of(vec![c.clone()]));
    assert!(!html.contains("Tokens"), "{html}");
    c.tokens = Some(Tokens {
        input: 1200,
        output: 300,
    });
    let html = drawn(cards_of(vec![c]));
    assert!(
        html.contains("<dt>Tokens</dt><dd>300 output, 1,200 input</dd>"),
        "{html}"
    );
}

#[test]
fn an_epic_shows_no_tokens_when_one_part_has_none() {
    // The rule of `cards`: an epic sums its parts only when every part has a
    // row, so the drawing never shows a sum that is a guess.
    let cards = fixture_cards();
    let epic = cards
        .epics
        .iter()
        .find(|c| c.issue == 20)
        .expect("the fixture's epic");
    assert_eq!(epic.tokens, None, "22 has no row");
    let html = landing(&cards, &fixture_kept());
    let block = epic_card(&html, 20);
    // The sum the panel refused is named, so the card is not read as a factory
    // that spent nothing at all.
    assert!(
        block.contains("<dt>Tokens</dt><dd>not shown: 1 of 2 parts has none</dd>"),
        "{block}"
    );
}

#[test]
fn a_card_says_how_long_ago_it_was_closed() {
    let html = landing(&fixture_cards(), &fixture_kept());
    let block = epic_card(&html, 20);
    // Closed 2026-11-02T09:00:00Z, drawn at 12:00:00Z the next day: 27 hours.
    assert!(
        block.contains("datetime=\"2026-11-02T09:00:00Z\""),
        "{block}"
    );
    assert!(block.contains("27 h ago"), "{block}");
}

#[test]
fn a_failed_read_keeps_the_cards_and_says_when() {
    let Reads { issues, .. } = reads();
    let mut kept = fixture_kept();
    let failed = now() - 600;
    kept.closed_failed(
        WEB,
        "GitHub answered 502 to the closed issues query".to_owned(),
        failed,
    );
    let html = landing(&fixture_cards(), &kept);
    // The head names the failure and its age.
    assert!(
        html.contains("acme-web's closed issues did not read (10 min ago)"),
        "{html}"
    );
    assert!(
        html.contains("acme-web's closed issues did not read (10 min ago)"),
        "{html}"
    );
    // The cards of that factory say their read failed, and the other's do not.
    assert!(
        epic_card(&html, 20).contains("read failed 10 min ago"),
        "{html}"
    );
    assert!(!epic_card(&html, 7).contains("read failed"), "{html}");
    // The issues are still the last they gave.
    assert!(html.contains("Checkout rework"), "{html}");
    assert!(!issues.is_empty());
}

#[test]
fn a_card_closed_after_the_failure_says_nothing_about_it() {
    let mut kept = fixture_kept();
    // The read failed before the card was closed, so the card is not stale.
    kept.closed_failed(WEB, "the socket closed".to_owned(), now() - 86_400 * 30);
    let html = landing(&fixture_cards(), &kept);
    assert!(!epic_card(&html, 20).contains("read failed"), "{html}");
}

#[test]
fn a_history_that_did_not_answer_keeps_its_hours_and_says_the_read_broke() {
    let mut kept = fixture_kept();
    kept.history_failed(
        API,
        "the gate's factory history exited 77".to_owned(),
        now() - 7_200,
    );
    let html = landing(&fixture_cards(), &kept);
    assert!(
        // Every value the page shows is escaped, the gate's reason with the rest.
        html.contains(
            "acme-api's history did not read (2 h ago): the gate&#39;s factory history exited 77."
        ),
        "{html}"
    );
    // The note names the broken read and its age; the tab keeps the state the
    // last good answer gave, which for the fixture's acme-api is no history.
    let api = tab_html(&html, API);
    assert!(api.contains("acme-api has no history"), "{api}");
}

// --- before the first read ----------------------------------------------------

#[test]
fn before_the_first_read_the_panel_says_so_and_shows_no_tabs() {
    let html = achievements::section(&Panel::Unread);
    assert!(html.contains("have not been read yet"), "{html}");
    assert!(html.contains("every 10 minutes"), "{html}");
    assert!(!html.contains("ach-switch"), "{html}");
    assert!(!html.contains("ach-tab"), "{html}");
    assert!(html.contains("<h2>Achievements</h2>"), "{html}");
}

#[test]
fn nothing_names_a_read_time_when_nothing_was_read() {
    let html = drawn(Cards::default());
    assert!(!html.contains("Read "), "{html}");
}

#[test]
fn the_note_of_a_fresh_read_is_one_sentence_and_no_more() {
    // Every read of the page worked and the page is drawn at the moment they
    // came in, so the note is that sentence alone: it must open and close like
    // one, and not run into the age the way a fragment without its period does.
    let mut kept = Kept::default();
    kept.set_closed(WEB, vec![closed(1)], now());
    kept.set_history(WEB, Vec::new(), false, now());
    let html = landing(&fixture_cards(), &kept);
    assert!(
        html.contains("<p class=\"usage-note\">Read 0 s ago.</p>"),
        "{html}"
    );
}

#[test]
fn the_note_of_an_old_read_names_the_age_and_no_failure() {
    let mut kept = Kept::default();
    kept.set_closed(WEB, vec![closed(1)], now() - 7_200);
    kept.set_history(WEB, Vec::new(), false, now() - 7_200);
    let html = landing(&fixture_cards(), &kept);
    assert!(
        html.contains("<p class=\"usage-note\">Read 2 h ago.</p>"),
        "{html}"
    );
}

// --- helpers ------------------------------------------------------------------

/// One tab's markup, up to the next.
fn tab_html<'a>(html: &'a str, key: &str) -> &'a str {
    let start = html
        .find(&format!("data-tab=\"{key}\""))
        .unwrap_or_else(|| panic!("no tab {key}: {html}"));
    let rest = &html[start..];
    let end = rest[1..].find("data-tab=\"").map_or(rest.len(), |e| e + 1);
    &rest[..end]
}

/// One card's `<li>`.
fn epic_card(html: &str, issue: u64) -> String {
    let mark = format!("#{issue}</a>");
    let plain = format!("#{issue}</span>");
    let at = html
        .find(&mark)
        .or_else(|| html.find(&plain))
        .unwrap_or_else(|| panic!("no card {issue}: {html}"));
    let start = html[..at].rfind("<li ").unwrap();
    let end = html[at..].find("</li>").unwrap() + at + 5;
    html[start..end].to_owned()
}

#[test]
fn the_head_of_the_all_tab_is_the_sum_of_the_factories() {
    let cards = fixture_cards();
    let all = cards.heads.first().expect("the All tab's head");
    assert_eq!(all.factory, None);
    assert_eq!(all.epics, 1);
    assert_eq!(all.tickets, 3);
    assert_eq!(all.success(), Some(67));
    // The head of a factory is its own.
    let web = cards
        .heads
        .iter()
        .find(|h| h.factory.as_deref() == Some(WEB))
        .unwrap();
    assert_eq!(web.tickets, 2);
    assert!(!web.no_history());
    let api = cards
        .heads
        .iter()
        .find(|h| h.factory.as_deref() == Some(API))
        .unwrap();
    assert!(api.no_history());
    assert_eq!(api.hours, None);
    assert_eq!(api.success(), None);
}

#[test]
fn the_all_tab_adds_cycles_and_not_rounded_percents() {
    // Two factories of three cycles each, two gone through in both: 4 of 6 is
    // 67%. Reconstructing the All tab from each factory's rounded 67 was how
    // the tab lost a cycle to the rounding step.
    let mut issues: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut lines: BTreeMap<String, achievements::History> = BTreeMap::new();
    let store: Vec<Vec<Value>> = [1, 2]
        .iter()
        .map(|_| {
            vec![
                run_with(1, "closed"),
                run_with(1, "closed"),
                run_with(1, "failed"),
            ]
        })
        .collect();
    for (f, runs) in [WEB, API].iter().zip(store.iter()) {
        issues.insert(f.to_string(), vec![closed(1)]);
        lines.insert(f.to_string(), Some(&runs[..]));
    }
    let cards = achievements::cards(&issues, &lines, &BTreeMap::new(), now());
    for h in &cards.heads[1..] {
        assert_eq!(h.success(), Some(67), "each factory on its own");
    }
    assert_eq!(cards.heads[0].success(), Some(67), "the true 4 of 6");
}

/// A cycle that ended in the window with `outcome`, long enough to be a try.
fn run_with(issue: u64, outcome: &str) -> Value {
    json!({"kind": "work", "issue": issue, "seconds": 3_600, "outcome": outcome, "ended": NOW})
}

#[test]
fn a_factory_head_lines_only_its_own_rows_of_by_issue() {
    // The gate's `by_issue` is by factory and issue, so the tokens of a tab
    // are its own factory's rows and no other's: a head that added a second
    // factory's rows would print a figure this factory never spent.
    let mut f = fixture();
    f["tokens"][API] = json!({ "7": { "input": 4000, "output": 900 } });
    let html = drawn_with(&f);
    let web = tab_html(&html, WEB);
    assert!(
        web.contains("<b>1,500</b> tokens for the 7 days (300 output, 1,200 input)"),
        "{web}"
    );
    // acme-api's 4,900, and neither of the two figures it is made of: the All
    // tab is where both factories belong.
    for never in ["4,900", "4,000", "900"] {
        assert!(!web.contains(never), "{never} in {web}");
    }
    let all = tab_html(&html, "");
    assert!(
        all.contains("<b>6,400</b> tokens for the 7 days (1,200 output, 5,200 input)"),
        "{all}"
    );
    // The other factory's tab holds its own tokens, not this one's. The head
    // line of a factory with no history does not print tokens at all, so the
    // card is where its own rows show.
    let api = tab_html(&html, API);
    assert!(
        api.contains("<dt>Tokens</dt><dd>900 output, 4,000 input</dd>"),
        "{api}"
    );
    for never in ["6,400", "1,500", "1,200 input"] {
        assert!(!api.contains(never), "{never} in {api}");
    }
}

#[test]
fn a_factory_kept_as_having_no_history_gives_the_cards_no_hours() {
    let mut kept = Kept::default();
    kept.set_closed(WEB, vec![closed(1)], now());
    kept.set_history(WEB, Vec::new(), true, now());
    let mut issues = BTreeMap::new();
    issues.insert(WEB.to_owned(), vec![closed(1)]);
    let mut lines = BTreeMap::new();
    lines.insert(WEB.to_owned(), kept.factories[WEB].history());
    let cards = achievements::cards(&issues, &lines, &BTreeMap::new(), now());
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    // A factory that has no history cannot say it worked no hours, so a card of
    // it has none rather than 0.
    assert_eq!(c.hours, None);
    assert_eq!(c.rate, None);
    assert_eq!(c.mark, Mark::None);
}

fn closed(n: u64) -> Value {
    json!({"__typename": "Issue", "number": n, "title": "T", "state": "CLOSED",
           "stateReason": "COMPLETED", "closedAt": NOW, "body": "",
           "labels": {"nodes": []}, "subIssues": {"nodes": []},
           "closedByPullRequestsReferences": {"nodes": []}})
}

#[test]
fn the_head_of_a_factory_is_its_own_and_the_all_tab_adds_them() {
    // Heads are built by the rule, which the cards' tests own; the drawing says
    // what a head of nothing is: nothing finished, and no hours, not an empty
    // panel with no word at all.
    let Reads {
        issues,
        answered,
        tokens,
        at,
    } = reads();
    let none: BTreeMap<String, achievements::History> = BTreeMap::new();
    let only_api: BTreeMap<String, Vec<Value>> =
        BTreeMap::from([(API.to_owned(), issues[API].clone())]);
    let cards = achievements::cards(&only_api, &none, &BTreeMap::new(), at);
    // No history given at all: the factory cannot say it worked on anything, so
    // every closed issue is drawn and the head counts them.
    assert!(cards.epics.is_empty());
    assert_eq!(cards.tickets.len(), 1);
    let html = landing(&cards, &Kept::default());
    assert!(
        html.contains("<b>0</b> epics and <b>1</b> ticket finished"),
        "{html}"
    );
    // Nothing was read of acme-web, so its tab says so rather than showing a
    // blank grid.
    assert!(html.contains("acme-web has not been read yet"), "{html}");
    assert!(!answered.is_empty());
    assert!(tokens.contains_key(WEB));
}

#[test]
fn a_factory_row_of_the_kept_read_is_what_the_panel_draws() {
    // The reader of the epic keeps one of these per factory; the panel reads
    // the two apart, so a GitHub failure still shows the hours.
    let mut kept = Kept::default();
    kept.set_closed(WEB, vec![closed(1)], now());
    kept.set_history(
        WEB,
        vec![json!({"kind": "work", "issue": 1, "seconds": 3_600})],
        false,
        now(),
    );
    let f: &Factory = &kept.factories[WEB];
    assert_eq!(f.issues.len(), 1);
    assert_eq!(f.history().map(|l| l.len()), Some(1));
    assert!(!f.no_history);
    assert_eq!(f.read_at(), Some(now()));
}

#[test]
/// The whole panel of one factory's page, printed for reading: a person's eye
/// is the only check that the words say what the fixture holds.
fn a_factorys_whole_panel_reads_as_one_factory() {
    let html = factory_page(&fixture_cards(), &fixture_kept(), WEB);
    println!("{html}");
    // No tabs at all on a factory's page, and its cards name no factory.
    assert!(!html.contains("ach-switch"), "{html}");
    assert!(!html.contains("ach-factory"), "{html}");
    // acme-web's own numbers, taken from its head alone: acme-api's one ticket
    // would make it read "1 ticket", and its tokens would join the sum.
    assert!(
        html.contains("<b>1</b> epics and <b>2</b> tickets finished"),
        "{html}"
    );
    assert!(html.contains("<b>3.3</b> active hours"), "{html}");
    assert!(
        !html.contains("A &lt;script&gt;alert(1)&lt;/script&gt;"),
        "the other factory's ticket: {html}"
    );
}

// --- what the panel is not ----------------------------------------------------

#[test]
fn a_panel_draws_every_class_and_a_dead_rule_is_caught() {
    // A rule of the panel's own that styles nothing drawn is a rule nobody
    // reads, and the one place the two lists can be set beside each other.
    // Every group of the fixture is drawn, so each of these appears once at
    // least; a class the drawing drops is caught here.
    let css = std::fs::read_to_string(assets().join("chat.css")).expect("chat.css");
    let mut html = landing(&fixture_cards(), &fixture_kept());
    // Three states the fixture alone does not reach: more cards than a group
    // draws, a card of a read that has broken, and a card with no medal.
    let html_of_many = drawn(cards_of(
        (1..=GROUP_MAX as u64 + 1).map(|i| card(i, WEB)).collect(),
    ));
    assert!(html_of_many.contains("ach-more"), "and N more");
    html.push_str(&html_of_many);
    html.push_str(&stale());
    assert!(html.contains("ach-stale"), "a card whose read failed");
    let mut unmarked = card(2, WEB);
    unmarked.mark = Mark::None;
    unmarked.success = Some(20);
    html.push_str(&drawn(cards_of(vec![unmarked])));
    let rules = classes_of(&css);
    assert!(!rules.is_empty(), "no .ach-* rule to check");
    for class in rules {
        assert!(
            html.contains(&format!("{class}\"")) || html.contains(&format!("{class} ")),
            ".{class} is drawn by nothing",
        );
    }
}

#[test]
fn the_switch_and_its_rules_stand_together() {
    // The script shows one tab at a time by putting `is-switched` on the panel,
    // and the sheet has no other way to hide a tab: `.ach-tab[hidden]` is what
    // makes `view.hidden` bite, and the two `.is-switched` rules hide the switch
    // before the script has run and the tab heading once it has. Drop any one
    // and a page with the script shows an empty panel with no error. The
    // `classes_of` walk cannot see them (no `ach-` token on the state class), so
    // this is the seam named in its doc, not a live rule that test reads.
    let css = std::fs::read_to_string(assets().join("chat.css")).expect("chat.css");
    for rule in [
        ".achievements:not(.is-switched) .ach-switch",
        ".achievements.is-switched .ach-tab h3",
        ".ach-tab[hidden]",
    ] {
        assert!(css.contains(rule), "{rule} is not in the sheet: {css}");
    }
    // And the precondition the toggle tests for: `body` gives a checked All
    // radio only when it draws the switch, so `again` and the class agree.
    let html = landing(&fixture_cards(), &fixture_kept());
    assert!(
        html.contains("class=\"usage-switch ach-switch\"")
            && html.contains("name=\"achievements\" value=\"\" checked>All"),
        "a panel with a switch must check All: {html}"
    );
}

/// Every `.ach-*` selector of a style sheet. A class is kept when its first
/// token is `ach-*`, so the drawing's state classes (`is-epic`) and the
/// script's attribute selector are checked by the base class they follow.
///
/// What it does not reach, and so what `the_switch_and_its_rules_stand_together`
/// pins by hand: the two `.is-switched` rules and `.ach-tab[hidden]`, which the
/// script's toggle depends on but which carry no `ach-` token for this walk.
///
/// What it does not do, and what keeps the check honest: a selector spans one
/// line (a rule that opens across lines is read as none), comments are not
/// stripped (a class named only in a comment would go unclaimed, not masked),
/// and a rule of a media query contributes its own class. The classes are then
/// matched as whole strings, so `.ach-mark i` asks the drawing for `ach-mark`
/// and nothing about the `i` under it: the drawing's own tests hold what each
/// element is.
fn classes_of(css: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in css.lines() {
        // A line holding no `{` opens nothing and is no selector: that leaves
        // out the `@media (max-width: 900px) {` of a media query, which holds
        // no class of the panel anyway, and any line of a rule's declarations.
        let Some(rule) = line.split('{').next().map(str::trim) else {
            continue;
        };
        if !rule.contains("ach-") {
            continue;
        }
        for part in rule.split([',', ' ', '>']) {
            let name = part.split([':', '[']).next().unwrap_or("");
            // A compound selector is checked by its `.ach-*` token: the state
            // class (`is-epic`) and the script's `[hidden]` belong to it.
            for token in name.split('.') {
                if let Some(rest) = token.strip_prefix("ach-")
                    && !out.iter().any(|seen: &String| seen == rest)
                {
                    out.push(format!("ach-{rest}"));
                }
            }
        }
    }
    out
}

/// The assets the pages link, so the style sheet is read beside the HTML the
/// panel draws.
fn assets() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets")
}

#[test]
fn a_ticket_closed_as_not_planned_is_no_card() {
    // The panel is what finished. A ticket the factory closed as not planned is
    // not an achievement, and its hours are not the factory's either.
    let mut not_planned = closed(1);
    not_planned["stateReason"] = json!("NOT_PLANNED");
    let cards = built(vec![closed(2), not_planned], one_run(2));
    assert!(cards.epics.is_empty());
    assert_eq!(
        cards.tickets.iter().map(|c| c.issue).collect::<Vec<_>>(),
        vec![2],
        "only the completed ticket is a card"
    );
}

#[test]
fn an_issue_that_does_not_read_as_a_closed_issue_is_no_card() {
    // Each gate reads its own key and fails closed: a node that does not say it
    // is a closed completed issue is not one, whatever else it holds.
    for (what, key, value) in [
        ("open", "state", json!("OPEN")),
        ("no state at all", "state", json!(null)),
        ("no closedAt", "closedAt", json!(null)),
        (
            "a closedAt that is not a moment",
            "closedAt",
            json!("last tuesday"),
        ),
    ] {
        let mut n = closed(1);
        n[key] = value;
        let cards = built(vec![n], one_run(1));
        assert!(
            cards.epics.is_empty() && cards.tickets.is_empty(),
            "{what} drew a card"
        );
    }
}

#[test]
fn a_cycle_that_never_started_is_no_hours_and_no_rate() {
    // A run with no end is not a try, and its seconds are not active time.
    let cards = built(
        vec![closed(1)],
        vec![
            run(1, 3_600),
            // No `ended`: the gate is still running it, or it died before it
            // said. Either way it is not a try, and its 9 000 s are not hours.
            json!({"kind": "work", "issue": 1, "seconds": 9_000}),
        ],
    );
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    assert_eq!(c.seconds, Some(3_600), "only the run that ended counts");
    assert_eq!(c.success, Some(100), "one try, and it went through");
}

#[test]
fn a_run_that_names_no_kind_is_no_hours_but_the_head_says_so() {
    // A line the panel cannot read is not a run of no seconds: the hours stay
    // what the lines that did read gave, and the head counts the line it could
    // not read rather than guessing at it.
    let cards = built(
        vec![closed(1)],
        vec![
            run(1, 3_600),
            // A flow the panel has no list for: it names itself, it ended, and
            // its hours cannot be guessed at.
            json!({"kind": "sync", "issue": 1, "seconds": 9_000, "ended": NOW}),
        ],
    );
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    assert_eq!(c.seconds, Some(3_600), "the unread line adds no hours");
    let head = &cards.heads[1];
    assert_eq!(
        head.unreadable(),
        Some(1),
        "and the head says there was one"
    );
}

#[test]
fn a_run_whose_time_will_not_read_counts_as_a_line_the_panel_could_not_read() {
    // A gate that starts printing `ended` without `started` must not be paid
    // for in free cycles: the line counts as one the panel could not read, and
    // adds no hours.
    let cards = built(
        vec![closed(1)],
        vec![json!({"kind": "work", "issue": 1, "ended": NOW})],
    );
    let head = &cards.heads[1];
    assert_eq!(
        head.unreadable(),
        Some(1),
        "a run with no seconds and no span is an unreadable line"
    );
    assert_eq!(head.hours, Some(0.0), "and it adds no hours");
}

#[test]
fn a_run_that_says_nothing_about_how_it_ended_is_not_a_try_that_went_through() {
    // The panel's rule is positive: a word it cannot name never moves the
    // percent or the medal, and neither does the absence of the word.
    let cards = built(
        vec![closed(1)],
        vec![json!({"kind": "work", "issue": 1, "seconds": 3_600, "ended": NOW})],
    );
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    assert_eq!(c.success, Some(0), "a silent run is not a success");
    assert_eq!(c.mark, Mark::None, "and earns no medal");
}

#[test]
fn a_park_that_names_no_reason_is_not_a_wait_on_a_merge() {
    // A park whose word is absent is not silently an ordinary park either: the
    // panel cannot tell it from a wait on a person, and does not guess.
    for (what, line) in [
        (
            "a flag with no reason",
            json!({"kind": "work", "issue": 1, "seconds": 3_600, "ended": NOW,
                    "parked": true}),
        ),
        (
            "an outcome of parked with no reason",
            json!({"kind": "work", "issue": 1, "seconds": 3_600, "ended": NOW,
                    "outcome": "parked"}),
        ),
        (
            "an empty reason",
            json!({"kind": "work", "issue": 1, "seconds": 3_600, "ended": NOW,
                    "parked": true, "parkReason": ""}),
        ),
    ] {
        let cards = built(vec![closed(1)], vec![line]);
        let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
        assert_eq!(c.success, Some(0), "{what} read as a try that went through");
    }
}

#[test]
fn a_parked_flag_reads_by_the_values_the_panel_names() {
    // The values are named, so the reading is decided and not accidental: the
    // words and forms tehas uses for "no park" read as not parked, and a value
    // the panel has no reading for reads as parked. A park that is not a wait
    // on a merge never counts as a success, so the guess is the safe one.
    for (value, parked) in [
        (json!(false), false),
        (json!("none"), false),
        (json!(null), false),
        (json!(0), false),
        (json!([]), false),
        (json!("0"), true),
        (json!("review"), true),
    ] {
        // `outcome` is `closed`, the word for a try that landed: if the flag is
        // read as parked, the park wins and the run did not go through (0);
        // if it is read as not parked, `closed` does and it did (100). That is
        // the only difference the flag carries, so it is what this pins. The
        // forms that mean "none" — false, 0, an empty list, null, the word
        // "none" — read as not parked; any other value is the reason and reads
        // as parked.
        let mut line = json!({"kind": "work", "issue": 1, "seconds": 3_600,
                             "ended": NOW, "outcome": "closed"});
        line["parked"] = value.clone();
        let cards = built(vec![closed(1)], vec![line]);
        let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
        let expected = if parked { Some(0) } else { Some(100) };
        assert_eq!(
            c.success, expected,
            "parked {value} read as parked: {parked}"
        );
    }
}

#[test]
fn a_merged_pull_request_gives_the_changed_lines_and_the_rate() {
    // The chain the ticket's throughput line is made of: a merged PR with a
    // diff, enough active time, and the two figures the card prints.
    let cards = built(vec![closed_with_pr(1, 120, 40)], vec![run(1, 3_600)]);
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    let rate = c.rate.expect("a rate above six minutes");
    assert_eq!(rate.lines, Some(160));
    assert_eq!(rate.throughput, Some(160.0), "160 lines in one hour");
    let html = landing(&cards, &Kept::default());
    assert!(html.contains("160 lines in 1.0 h"), "{html}");
}

#[test]
fn a_ticket_with_no_merged_pull_request_draws_no_throughput_line() {
    // `rate.lines` is `Some(changed)` exactly when a throughput is drawn, so
    // `under`'s "no merged pull request" arm is not reachable through the
    // drawing: a ticket with no merged PR has no lines, no throughput, and no
    // throughput line at all. This pins that, so the word is not made
    // always-true (or always-absent) by a reader of #375/#376 that misreads
    // `merged` — the line is simply not drawn, which is what the invariant
    // `throughput.is_some() == lines.is_some()` guarantees.
    let cards = built(vec![closed(1)], vec![run(1, 3_600)]);
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    let rate = c.rate.expect("the run gives active time");
    assert_eq!(rate.lines, None, "no pull request, no lines");
    assert_eq!(rate.throughput, None, "no lines, no throughput");
    let html = landing(&cards, &Kept::default());
    assert!(
        !html.contains("Throughput"),
        "a ticket with no lines draws no throughput line: {html}"
    );
    assert!(!html.contains("no merged pull request"), "{html}");
    // A merged PR of zero changed lines is the same case through the reader: no
    // lines to divide, so no line is drawn — not "0 lines", which would imply a
    // rate that is not there.
    let cards = built(vec![closed_with_pr(2, 0, 0)], vec![run(2, 3_600)]);
    let c = cards.tickets.iter().find(|c| c.issue == 2).expect("a card");
    let rate = c.rate.expect("the run gives active time");
    assert_eq!(rate.lines, None, "a merged PR of no diff is no lines");
    assert_eq!(rate.throughput, None, "no diff, no rate");
    let html = landing(&cards, &Kept::default());
    assert!(!html.contains("0 lines"), "no phantom zero rate: {html}");
    assert!(!html.contains("Throughput"), "{html}");
}

#[test]
fn a_pull_request_the_read_does_not_say_was_merged_adds_no_lines() {
    // `merged` and `mergedAt` are the gate: a closed PR, or one with no moment,
    // is not a diff the card may count; nor is a diff that does not read.
    for (what, pr) in [
        (
            "not merged",
            json!({"merged": false, "mergedAt": NOW, "additions": 10, "deletions": 5}),
        ),
        (
            "no mergedAt",
            json!({"merged": true, "additions": 10, "deletions": 5}),
        ),
        (
            "an empty mergedAt",
            json!({"merged": true, "mergedAt": "", "additions": 10, "deletions": 5}),
        ),
        (
            "sides that do not read",
            json!({"merged": true, "mergedAt": NOW, "additions": "many", "deletions": null}),
        ),
    ] {
        let mut node = closed(1);
        node["closedByPullRequestsReferences"]["nodes"] = json!([pr]);
        let cards = built(vec![node], vec![run(1, 3_600)]);
        let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
        let rate = c.rate.expect("the run is long enough for a rate");
        assert_eq!(rate.lines, None, "{what} was counted as a diff");
        assert_eq!(rate.throughput, None, "{what} gave a rate");
    }
}

#[test]
fn a_diff_beyond_the_ceiling_is_clamped_and_not_wrapped() {
    // A number that is not a diff cannot turn the card's lines into 18 billion
    // of them: each side is clamped before it is added, and the total after.
    let mut node = closed(1);
    node["closedByPullRequestsReferences"]["nodes"] = json!([
        {"merged": true, "mergedAt": NOW, "additions": u64::MAX, "deletions": u64::MAX},
        {"merged": true, "mergedAt": NOW, "additions": 1, "deletions": 0},
    ]);
    let cards = built(vec![node], vec![run(1, 3_600)]);
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    let rate = c.rate.expect("a rate");
    assert_eq!(rate.lines, Some(100_000), "the ceiling, not a wrap");
}

/// A closed node whose one pull request was merged with a diff of `additions`
/// and `deletions`: the four keys `changed_lines` reads, and nothing else.
fn closed_with_pr(n: u64, additions: u64, deletions: u64) -> Value {
    let mut node = closed(n);
    node["closedByPullRequestsReferences"]["nodes"] = json!([
        {"number": 9, "merged": true, "mergedAt": NOW, "additions": additions, "deletions": deletions}
    ]);
    node
}

#[test]
fn the_changed_lines_keys_are_the_four_the_reader_names() {
    // `changed_lines` is the one owner of the shape of a closed pull request,
    // so the keys it reads are named here: a rename fails a test rather than
    // drawing blanks through the real path.
    let src = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/achievements.rs"),
    )
    .expect("achievements.rs");
    let body = src
        .split("fn changed_lines(issue: &Value) -> u64 {")
        .nth(1)
        .expect("changed_lines")
        .split("\n}")
        .next()
        .expect("its body");
    for key in ["merged", "mergedAt", "additions", "deletions"] {
        assert!(body.contains(&format!("\"{key}\"")), "{key} is not read");
    }
}

#[test]
fn the_panel_and_the_queue_call_the_same_node_an_epic() {
    // `github`'s EPIC is private, so the panel keeps its own copy of the label.
    // This is the pin that copy needs: the same node is an epic to the queue's
    // view and to the panel, and no epic to both. Rename either label and an
    // assert fails instead of the epic drawing as two loose tickets.
    for (node, is_epic) in [
        (
            json!({"number": 20, "labels": {"nodes": [{"name": "epic"}]},
                   "subIssues": {"nodes": []}}),
            true,
        ),
        (
            json!({"number": 20, "labels": {"nodes": []},
                   "subIssues": {"nodes": [{"number": 21}]}}),
            true,
        ),
        (
            json!({"number": 20, "labels": {"nodes": [{"name": "tehas:ready"}]},
                   "subIssues": {"nodes": []}}),
            false,
        ),
    ] {
        let issue = node["number"].as_u64().unwrap();
        // The panel's own reading, through the only door it has: an epic is a
        // card of the Epics group. The node's own labels and sub-issues go on
        // the closed card, and a history line of its own makes it the factory's
        // work, which is what a card requires.
        let mut node_closed = closed(issue);
        node_closed["labels"] = node["labels"].clone();
        node_closed["subIssues"] = node["subIssues"].clone();
        let cards = built(vec![node_closed], vec![run(issue, 3_600)]);
        let as_epic = cards.epics.iter().any(|c| c.issue == issue);
        assert_eq!(as_epic, is_epic, "the panel read the node as {as_epic}");
        // And the queue agrees on the same labels and sub-issues.
        let open = json!({"number": issue, "__typename": "Issue", "state": "OPEN",
                         "title": "x", "labels": node["labels"].clone(),
                         "subIssues": node["subIssues"].clone()});
        let view = foreman::github::view(&[open], &BTreeSet::new(), &BTreeSet::new());
        assert_eq!(
            view.epics.contains_key(&issue),
            is_epic,
            "the queue did not read the same node the same way"
        );
    }
}

#[test]
fn a_broken_closed_read_says_why_and_the_reason_is_escaped() {
    // The note says why the closed-issue read broke, as the history one did:
    // the reason is text the panel did not write, so it is escaped.
    let mut kept = Kept::default();
    kept.set_closed(WEB, vec![closed(1)], now() - 86_400);
    kept.closed_failed(WEB, "the gate said \"<nope>\"".to_owned(), now() - 600);
    let mut c = card(1, WEB);
    c.closed_at = now() - 86_400;
    let html = landing(&cards_of(vec![c]), &kept);
    assert!(
        html.contains(
            "acme-web's closed issues did not read (10 min ago): the gate said &quot;&lt;nope&gt;&quot;"
        ),
        "{html}"
    );
    // The card itself still marks itself as one the page is keeping.
    assert!(html.contains("read failed 10 min ago"), "{html}");
}

#[test]
fn a_long_failure_reason_is_cut_and_the_page_stays_a_page() {
    let mut kept = Kept::default();
    kept.set_closed(WEB, vec![closed(1)], now() - 600);
    kept.history_failed(WEB, "/x".repeat(4_000), now() - 600);
    let html = landing(&cards_of(vec![card(1, WEB)]), &kept);
    assert!(html.contains("/x/x/x"), "{html}");
    let note = html
        .split("<p class=\"usage-note\">")
        .nth(1)
        .expect("the note")
        .split("</p>")
        .next()
        .unwrap();
    assert!(
        note.chars().count() < 600,
        "the note is {} long",
        note.chars().count()
    );
}

#[test]
fn the_page_keeps_the_newest_reads_and_says_what_it_left_out() {
    // What one verb prints cannot set the cost of every page: the kept set is
    // bounded, and the note says how much of it the page did not read.
    let many = (0..(Kept::KEEP_MAX as u64 + 7))
        .map(|i| closed(i + 1))
        .collect();
    let mut kept = Kept::default();
    kept.set_closed(WEB, many, now());
    kept.set_history(WEB, Vec::new(), false, now());
    assert_eq!(kept.factories[WEB].issues.len(), Kept::KEEP_MAX);
    assert_eq!(kept.factories[WEB].refused_closed, 7);
    let html = landing(&cards_of(vec![card(1, WEB)]), &kept);
    assert!(
        html.contains("7 issues were left out of the cards"),
        "{html}"
    );
    // A read the cap does not reach says nothing about it.
    let mut few = Kept::default();
    few.set_closed(WEB, vec![closed(1)], now());
    few.set_history(WEB, Vec::new(), false, now());
    assert_eq!(few.factories[WEB].refused_closed, 0);
    let quiet = landing(&cards_of(vec![card(1, WEB)]), &few);
    assert!(!quiet.contains("left out of the cards"), "{quiet}");
}

#[test]
fn a_repository_the_settings_got_wrong_draws_no_link() {
    // The settings narrow the character class, but a value that passes
    // `settings::is_repo` can still be host-shaped or carry a `..` segment,
    // each of which would walk a card's link off a GitHub repository. Such a
    // value draws the bare number, as a factory with no repository does.
    for bad in [
        "evil.com/x",
        "acme/../../etc",
        ".acme/web",
        "acme/a..b",
        "acme/.",
        "acme/",
        "/web",
        "no-slash",
    ] {
        let html = landed_with_repo(bad);
        assert!(
            html.contains("<span class=\"ach-issue\">#1</span>"),
            "{bad:?} drew a link: {html}"
        );
        assert!(!html.contains(bad), "{bad:?} reached the page: {html}");
    }
    // And a good one still links.
    let html = landed_with_repo("acme/web");
    assert!(
        html.contains("href=\"https://github.com/acme/web/issues/1\""),
        "{html}"
    );
}

/// The landing panel of one card of WEB with `repo` as its repository.
fn landed_with_repo(repo: &str) -> String {
    let cards = cards_of(vec![card(1, WEB)]);
    let repos = BTreeMap::from([(WEB.to_owned(), repo.to_owned())]);
    achievements::section(&Panel::Read {
        cards: &cards,
        kept: &Kept::default(),
        repos: &repos,
        factories: &[WEB.to_owned()],
        tabs: false,
        now: now(),
    })
}

#[test]
fn a_ticket_below_six_minutes_shows_no_rate() {
    // A few lines in a few seconds is not a rate: the pull request is there and
    // the diff is real, and only the six active minutes are missing.
    let cards = built(
        vec![closed_with_pr(1, 40, 0)],
        vec![json!({"kind": "work", "issue": 1, "seconds": 60, "outcome": "closed", "ended": NOW})],
    );
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    assert_eq!(c.rate, None, "no rate below six active minutes");
    assert_eq!(c.seconds, Some(60), "its hours are still its own");
}

/// The cards of closed issues seen against the history lines the gate gave.
fn built(issues: Vec<Value>, runs: Vec<Value>) -> Cards {
    let mut by = BTreeMap::new();
    by.insert(WEB.to_owned(), issues);
    let mut lines = BTreeMap::new();
    lines.insert(WEB.to_owned(), Some(&runs[..]));
    achievements::cards(&by, &lines, &BTreeMap::new(), now())
}

fn one_run(n: u64) -> Vec<Value> {
    vec![run(n, 3_600)]
}

/// A cycle that ended, and worked `s` seconds of the window.
fn run(n: u64, s: i64) -> Value {
    json!({"kind": "work", "issue": n, "seconds": s, "outcome": "closed", "ended": NOW})
}
