//! Millwright's activity: read from its memory as `mw-mem act` writes it,
//! and drawn as the landing page's panel.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rusqlite::{Connection, params};
use testing::TestDir;
use workshop::pages::TicketLinks;
use workshop_sync::{Act, ActivityKept as Kept, LATEST};

fn dir() -> TestDir {
    TestDir::new("chat-activity")
}

/// The actions table as `mw-mem init` makes it.
fn memory(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE actions (
           at TEXT NOT NULL, industry TEXT NOT NULL, factory TEXT NOT NULL,
           issue INTEGER NOT NULL, verb TEXT NOT NULL, detail TEXT NOT NULL,
           skills TEXT NOT NULL DEFAULT '');",
    )
    .unwrap();
    db
}

fn act(db: &Connection, at: &str, factory: &str, issue: i64, verb: &str, detail: &str) {
    db.execute(
        "INSERT INTO actions (at, industry, factory, issue, verb, detail) VALUES (?1, 'i', ?2, ?3, ?4, ?5)",
        params![at, factory, issue, verb, detail],
    )
    .unwrap();
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn a(seq: i64, at: i64, factory: &str, issue: u64, verb: &str, detail: &str) -> Act {
    Act {
        seq,
        at,
        factory: factory.to_owned(),
        issue,
        verb: verb.to_owned(),
        detail: detail.to_owned(),
    }
}

#[test]
fn a_memory_not_there_yet_has_no_actions() {
    let d = dir();
    let got = workshop_sync::read(&d.path().join("memory.db"), &names(&["web"])).unwrap();
    assert!(got.is_empty());
}

#[test]
fn a_memory_with_no_actions_table_has_no_actions() {
    let d = dir();
    let path = d.path().join("memory.db");
    Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE TABLE cases (id INTEGER);")
        .unwrap();
    assert!(
        workshop_sync::read(&path, &names(&["web"]))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn each_factory_gives_its_latest_and_others_are_left_out() {
    let d = dir();
    let path = d.path().join("memory.db");
    let db = memory(&path);
    for i in 0..30 {
        act(
            &db,
            &format!("2026-11-01T10:{i:02}:00Z"),
            "web",
            i,
            "label",
            "x",
        );
    }
    act(&db, "2026-11-02T08:00:00Z", "api", 7, "body", "rewrote it");
    act(
        &db,
        "2026-11-02T09:00:00Z",
        "elsewhere",
        1,
        "label",
        "not ours",
    );
    act(&db, "not a time", "api", 8, "label", "no time");
    let got = workshop_sync::read(&path, &names(&["web", "api"])).unwrap();
    let web: Vec<_> = got.iter().filter(|a| a.factory == "web").collect();
    assert_eq!(web.len(), LATEST as usize);
    assert_eq!(web[0].issue, 29, "newest first");
    assert!(got.iter().all(|a| a.factory != "elsewhere"));
    let api: Vec<_> = got.iter().filter(|a| a.factory == "api").collect();
    assert_eq!(api.len(), 1, "a row whose time does not read is left out");
    assert_eq!(api[0].at, 1_793_606_400);
    assert_eq!(api[0].detail, "rewrote it");
}

#[test]
fn the_whole_view_takes_the_newest_across_factories() {
    let mut acts = Vec::new();
    for i in 0..LATEST {
        acts.push(a(i64::from(i), i64::from(i), "web", 1, "label", "old"));
    }
    acts.push(a(100, 1000, "api", 2, "body", "newest"));
    let all = workshop_sync::latest(&acts, None);
    assert_eq!(all.len(), LATEST as usize);
    assert_eq!(all[0].detail, "newest");
    assert!(all.iter().all(|x| x.at != 0), "the oldest fell off");
    let api = workshop_sync::latest(&acts, Some("api"));
    assert_eq!(api.len(), 1);
}

#[test]
fn actions_in_one_second_keep_the_order_they_were_logged() {
    let acts = vec![
        a(1, 50, "web", 1, "label", "first"),
        a(2, 50, "web", 2, "label", "second"),
    ];
    let got = workshop_sync::latest(&acts, None);
    assert_eq!(got[0].detail, "second");
}

fn no_links() -> TicketLinks<'static> {
    static NONE: BTreeMap<String, String> = BTreeMap::new();
    TicketLinks {
        landing: None,
        repos: &NONE,
    }
}

fn drawn(acts: Vec<Act>) -> String {
    workshop::activity_section(
        &Kept {
            acts: Some(acts),
            failed: None,
        },
        &names(&["api", "web"]),
        &TicketLinks {
            landing: Some("https://industry.example.org"),
            repos: &BTreeMap::from([("web".to_owned(), "acme/web".to_owned())]),
        },
        1_000_000,
    )
}

#[test]
fn the_panel_has_a_view_for_all_and_each_factory() {
    let html = drawn(vec![a(
        1,
        1_000_000 - 7200,
        "web",
        12,
        "label",
        "queued it",
    )]);
    assert!(html.contains("value=\"\" checked>All</label>"), "{html}");
    assert!(html.contains("value=\"api\">api</label>"), "{html}");
    assert!(html.contains("value=\"web\">web</label>"), "{html}");
    assert!(html.contains("data-tab=\"\""), "{html}");
    assert!(html.contains("data-tab=\"web\""), "{html}");
    assert!(html.contains("data-tab=\"api\""), "{html}");
    assert!(html.contains("2 h ago"), "{html}");
    assert!(html.contains("datetime=\"1970-01-12T11:46:40Z\""), "{html}");
    // Twice: in the whole view and in web's.
    assert_eq!(html.matches("queued it").count(), 2, "{html}");
}

#[test]
fn a_ticket_links_to_its_ticket_page_when_its_factory_has_one() {
    let html = drawn(vec![
        a(1, 1, "web", 12, "label", "x"),
        a(2, 2, "api", 9, "label", "y"),
        a(3, 3, "api", 0, "limit", "cleared the limit"),
    ]);
    // The ticket's page in the shell, on the landing site, and not the
    // factory site's old address, which only redirects there (#2098).
    assert!(
        html.contains("href=\"https://industry.example.org/f/web/t/12\""),
        "{html}"
    );
    assert!(!html.contains("/host/ticket/"), "{html}");
    assert!(
        html.contains("<span class=\"act-ticket\">#9</span>"),
        "{html}"
    );
    assert!(html.contains("act-ticket quiet\">factory</span>"), "{html}");
}

#[test]
fn what_millwright_wrote_is_escaped() {
    let html = drawn(vec![a(1, 1, "web", 1, "<b>", "<script>alert(1)</script>")]);
    assert!(!html.contains("<script>"), "{html}");
    assert!(html.contains("&lt;script&gt;"), "{html}");
    assert!(html.contains("&lt;b&gt;"), "{html}");
}

#[test]
fn a_factory_with_nothing_logged_says_so() {
    let html = drawn(vec![a(1, 1, "web", 1, "label", "x")]);
    let api = html.split("data-tab=\"api\"").nth(1).unwrap();
    assert!(api.contains("No actions logged yet."), "{html}");
}

#[test]
fn before_the_first_read_the_panel_says_so() {
    let html = workshop::activity_section(&Kept::default(), &names(&["web"]), &no_links(), 0);
    assert!(html.contains("has not been read yet"), "{html}");
    assert!(!html.contains("act-switch"), "{html}");
}

#[test]
fn a_failed_read_keeps_the_last_and_says_why() {
    let html = workshop::activity_section(
        &Kept {
            acts: Some(vec![a(1, 1, "web", 1, "label", "kept")]),
            failed: Some("database is locked".to_owned()),
        },
        &names(&["web"]),
        &no_links(),
        10,
    );
    assert!(html.contains("did not read: database is locked"), "{html}");
    assert!(html.contains("kept"), "{html}");
}

#[test]
fn notes_and_checks_are_not_read_and_do_not_take_a_place() {
    let d = dir();
    let path = d.path().join("memory.db");
    let db = memory(&path);
    for i in 0..30 {
        act(
            &db,
            &format!("2026-11-01T11:{i:02}:00Z"),
            "web",
            0,
            if i % 2 == 0 { "note" } else { "Checked" },
            "looked, all fine",
        );
    }
    act(&db, "2026-11-01T10:00:00Z", "web", 5, "label", "queued it");
    let got = workshop_sync::read(&path, &names(&["web"])).unwrap();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].verb, "label");
}

#[test]
fn the_panel_leaves_out_what_changed_nothing() {
    let html = drawn(vec![
        a(1, 1, "web", 0, "note", "third lens returned 5 candidates"),
        a(2, 2, "web", 0, "ok", "checked, everything is ok"),
        a(
            3,
            3,
            "web",
            12,
            "file",
            "backlog#449: a second env-file parser",
        ),
    ]);
    assert!(!html.contains("candidates"), "{html}");
    assert!(!html.contains("everything is ok"), "{html}");
    assert!(html.contains("backlog#449"), "{html}");
}

#[test]
fn a_short_why_is_one_line_as_written() {
    assert_eq!(
        workshop::line("queued with tehas:ready"),
        ("queued with tehas:ready".to_owned(), false)
    );
    assert_eq!(
        workshop::line("  queued   with\ttehas:ready "),
        ("queued with tehas:ready".to_owned(), true)
    );
}

#[test]
fn a_long_why_is_cut_at_a_word_and_the_rest_is_in_the_title() {
    let long = "word ".repeat(60);
    let (shown, cut) = workshop::line(&long);
    assert!(cut);
    assert!(shown.chars().count() <= workshop::LINE, "{shown}");
    assert!(shown.ends_with("word…"), "{shown}");
    let (first, cut) = workshop::line("first line\nsecond line");
    assert_eq!(first, "first line");
    assert!(cut);
    let html = drawn(vec![a(1, 1, "web", 1, "file", &long)]);
    assert!(
        html.contains(&format!("title=\"{}\"", long.trim())),
        "{html}"
    );
}

#[test]
fn one_long_word_is_cut_too() {
    let (shown, cut) = workshop::line(&"x".repeat(400));
    assert!(cut);
    assert_eq!(shown.chars().count(), workshop::LINE);
}

/// The memory is the agent's sessions' file, in the agent's folder: the
/// workshop reads it where it is and follows no link put in its place, so
/// a link there to a file of the workshop's reads as an error, never as
/// that file's rows.
#[test]
fn the_activity_follows_no_link_in_the_memorys_place() {
    let d = dir();
    let other = d.path().join("other.db");
    let db = memory(&other);
    act(&db, "2026-11-01T10:00:00Z", "web", 1, "label", "theirs");
    drop(db);
    let path = d.path().join("memory.db");
    std::os::unix::fs::symlink(&other, &path).unwrap();
    let got = workshop_sync::read(&path, &names(&["web"]));
    assert!(got.is_err(), "{got:?}");
}
