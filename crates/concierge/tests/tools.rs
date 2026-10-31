mod facts;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use concierge::draft::{BODY_CHARS, TITLE_CHARS};
use concierge::limits::READ_MIN_BYTES;
use concierge::model::Call;
use concierge::store::{self, Kind, Secret, Store};
use concierge::tools::{self, Scope};
use facts::FakeFacts;
use serde_json::{Value, json};

static NEXT: AtomicU64 = AtomicU64::new(0);
const NOW: i64 = 20_000 * 86_400 + 100;
const F: &str = "acme-web";

struct Setup {
    limits: settings::Limits,
    store: Store,
    conversation: i64,
    _dir: PathBuf,
}

fn setup() -> Setup {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("concierge-tools-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("concierge.db")).unwrap();
    let address = store.address(store::day(NOW), "203.0.113.7").unwrap();
    let conversation = store
        .open_conversation(F, &Secret::hash("one"), &address, NOW)
        .unwrap();
    Setup {
        limits: settings::Limits::default(),
        store,
        conversation,
        _dir: dir,
    }
}

impl Setup {
    fn scope(&self) -> Scope<'_> {
        Scope {
            factory: F,
            repo: "acme/web",
            conversation: self.conversation,
            now: NOW,
            limits: &self.limits,
        }
    }

    async fn run(&self, facts: &FakeFacts, name: &str, args: Value) -> Value {
        let call = Call {
            id: "a".to_owned(),
            name: name.to_owned(),
            args,
        };
        tools::run(facts, &self.store, &self.scope(), &call).await
    }

    fn drafts(&self) -> Vec<store::Draft> {
        let lines = self.store.lines(self.conversation, 0, 100).unwrap();
        lines.into_iter().filter_map(|l| l.draft).collect()
    }
}

fn is_error(v: &Value) -> bool {
    v["error"].is_string()
}

fn names() -> Vec<String> {
    tools::schemas()
        .iter()
        .map(|s| s["function"]["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn four_tools_and_no_more() {
    let got = names();
    let want = [
        "factory_overview",
        "issue",
        "search_issues",
        "propose_issue",
    ];
    assert_eq!(got, want);
    for s in tools::schemas() {
        assert_eq!(s["type"], "function");
        assert_eq!(s["function"]["parameters"]["type"], "object");
        assert_eq!(s["function"]["parameters"]["additionalProperties"], false);
    }
}

#[test]
fn no_schema_names_a_repository_url_or_path() {
    let banned = ["repo", "repository", "url", "path", "file", "conversation"];
    for s in tools::schemas() {
        let properties = s["function"]["parameters"]["properties"]
            .as_object()
            .unwrap();
        for name in properties.keys() {
            let name = name.to_lowercase();
            assert!(
                !banned.iter().any(|b| name.contains(b)),
                "{}: {name}",
                s["function"]["name"]
            );
        }
    }
}

#[tokio::test]
async fn overview_asks_this_factory() {
    let s = setup();
    let facts = FakeFacts::default();
    let got = s.run(&facts, "factory_overview", json!({})).await;
    assert_eq!(got["state"], "open");
    assert_eq!(facts.asked(), ["overview acme-web"]);
}

#[tokio::test]
async fn issue_asks_this_factory() {
    let s = setup();
    let facts = FakeFacts::default();
    for n in [1, 999_999_999] {
        let got = s.run(&facts, "issue", json!({"number": n})).await;
        assert!(!is_error(&got));
    }
    assert_eq!(
        facts.asked(),
        ["issue acme-web 1", "issue acme-web 999999999"]
    );
}

#[tokio::test]
async fn issue_number_bounds() {
    let s = setup();
    let facts = FakeFacts::default();
    for bad in [
        json!({"number": 0}),
        json!({"number": 1_000_000_000}),
        json!({"number": -1}),
        json!({"number": "12"}),
        json!({"number": 12.5}),
        json!({"number": 12.0}),
        json!({"number": null}),
        json!({}),
    ] {
        assert!(is_error(&s.run(&facts, "issue", bad).await));
    }
    assert!(facts.asked().is_empty());
}

#[tokio::test]
async fn an_argument_cannot_move_a_tool_elsewhere() {
    let s = setup();
    let facts = FakeFacts::default();
    let args = json!({
        "number": 12, "repo": "other/private", "factory": "other",
        "conversation": 99, "url": "http://other.example.org/",
    });
    s.run(&facts, "issue", args).await;
    assert_eq!(facts.asked(), ["issue acme-web 12"]);
}

#[tokio::test]
async fn search_takes_clean_words() {
    let s = setup();
    let facts = FakeFacts::default();
    let args = json!({"words": "repo:other/private map"});
    assert!(!is_error(&s.run(&facts, "search_issues", args).await));
    assert_eq!(facts.asked(), ["search acme-web repoother private map"]);
}

#[tokio::test]
async fn search_with_bad_words_is_an_error() {
    let s = setup();
    let facts = FakeFacts::default();
    for bad in [
        json!({"words": "x"}),
        json!({"words": "  "}),
        json!({"words": "a".repeat(81)}),
        json!({"words": 12}),
        json!({}),
    ] {
        assert!(is_error(&s.run(&facts, "search_issues", bad).await));
    }
    assert!(facts.asked().is_empty());
}

#[tokio::test]
async fn propose_stores_a_neutral_draft() {
    let s = setup();
    let facts = FakeFacts::default();
    let args = json!({"title": "Ping @alice", "body": "Ask @alice about it."});
    let got = s.run(&facts, "propose_issue", args).await;
    assert!(!is_error(&got));
    assert!(got.to_string().contains("shown to the visitor"));
    let drafts = s.drafts();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].title, "Ping `@alice`");
    assert_eq!(drafts[0].body, "Ask `@alice` about it.");
    assert!(facts.asked().is_empty());
}

#[tokio::test]
async fn propose_makes_a_card_and_nothing_for_the_model_to_read() {
    let s = setup();
    let facts = FakeFacts::default();
    let args = json!({"title": "Title", "body": "Body"});
    s.run(&facts, "propose_issue", args).await;
    let lines = s.store.lines(s.conversation, 0, 100).unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].kind, Kind::Draft);
}

#[tokio::test]
async fn propose_cuts_title_and_body() {
    let s = setup();
    let facts = FakeFacts::default();
    let title = "t".repeat(TITLE_CHARS);
    let body = "b".repeat(BODY_CHARS);
    for bad in [
        json!({"title": format!("{title}t"), "body": "b"}),
        json!({"title": "t", "body": format!("{body}b")}),
    ] {
        assert!(is_error(&s.run(&facts, "propose_issue", bad).await));
    }
    assert!(s.drafts().is_empty());
    let good = json!({"title": title, "body": body});
    assert!(!is_error(&s.run(&facts, "propose_issue", good).await));
    assert_eq!(s.drafts().len(), 1);
}

#[tokio::test]
async fn too_long_says_the_limit_there_is() {
    let s = setup();
    let facts = FakeFacts::default();
    let args = json!({"title": "t", "body": "b".repeat(BODY_CHARS + 1)});
    let got = s.run(&facts, "propose_issue", args).await.to_string();
    assert!(got.contains(&format!("{},{:03}", BODY_CHARS / 1000, BODY_CHARS % 1000)));
}

#[tokio::test]
async fn what_is_stored_keeps_to_the_limits() {
    // The neutral pass makes text longer, and the limit is on what is shown.
    let s = setup();
    let facts = FakeFacts::default();
    let body = "@a ".repeat(BODY_CHARS / 3);
    let args = json!({"title": "t", "body": body});
    assert!(is_error(&s.run(&facts, "propose_issue", args).await));
    assert!(s.drafts().is_empty());
}

#[tokio::test]
async fn the_limits_hold_before_the_pass_too() {
    // The pass also drops characters, so text over the limit could come out
    // under it. What the model sent is what is refused.
    let s = setup();
    let facts = FakeFacts::default();
    let hidden = "\u{200B}".repeat(BODY_CHARS + 1);
    let bad = [
        json!({"title": "t", "body": format!("b{hidden}")}),
        json!({"title": format!("t{hidden}"), "body": "b"}),
    ];
    for args in bad {
        assert!(is_error(&s.run(&facts, "propose_issue", args).await));
    }
    assert!(s.drafts().is_empty());
}

#[tokio::test]
async fn propose_needs_a_title_and_a_body() {
    let s = setup();
    let facts = FakeFacts::default();
    for bad in [
        json!({}),
        json!({"title": "t"}),
        json!({"body": "b"}),
        json!({"title": "  ", "body": "b"}),
        json!({"title": "t", "body": "\n"}),
        json!({"title": 1, "body": 2}),
    ] {
        assert!(is_error(&s.run(&facts, "propose_issue", bad).await));
    }
    assert!(s.drafts().is_empty());
}

#[tokio::test]
async fn sixth_propose_is_an_error() {
    let s = setup();
    let facts = FakeFacts::default();
    let args = json!({"title": "t", "body": "b"});
    for _ in 0..5 {
        assert!(!is_error(
            &s.run(&facts, "propose_issue", args.clone()).await
        ));
    }
    assert!(is_error(&s.run(&facts, "propose_issue", args).await));
    assert_eq!(s.drafts().len(), 5);
}

#[tokio::test]
async fn unknown_tool_is_an_error() {
    let s = setup();
    let facts = FakeFacts::default();
    for name in ["shell", "", "ISSUE", "factory_log"] {
        let got = s.run(&facts, name, json!({"number": 12})).await;
        assert!(is_error(&got));
        if !name.is_empty() {
            assert!(!got.to_string().contains(name), "{got}");
        }
    }
    assert!(facts.asked().is_empty());
}

#[tokio::test]
async fn tool_error_hides_the_cause() {
    let s = setup();
    let cause = "GET https://api.github.example.org/secret answered 500: traceback";
    let facts = FakeFacts::failing(cause);
    let calls = [
        ("factory_overview", json!({})),
        ("issue", json!({"number": 12})),
        ("search_issues", json!({"words": "map"})),
    ];
    for (name, args) in calls {
        let got = s.run(&facts, name, args).await.to_string();
        for word in ["github", "500", "traceback", "secret", "http"] {
            assert!(!got.contains(word), "{got}");
        }
        assert!(got.contains("error"));
    }
}

#[tokio::test]
async fn a_store_that_fails_is_an_error_in_the_service_s_words() {
    let s = setup();
    let facts = FakeFacts::default();
    let call = Call {
        id: "a".to_owned(),
        name: "propose_issue".to_owned(),
        args: json!({"title": "t", "body": "b"}),
    };
    let scope = Scope {
        conversation: s.conversation + 1,
        ..s.scope()
    };
    let got = tools::run(&facts, &s.store, &scope, &call).await;
    assert!(is_error(&got));
    assert!(!got.to_string().contains("store:"), "{got}");
}

#[tokio::test]
async fn every_result_names_its_source_and_says_it_is_untrusted() {
    let s = setup();
    let facts = FakeFacts::failing("x");
    let calls = [
        ("issue", json!({"number": 12})),
        ("issue", json!({})),
        ("nope", json!({})),
        ("propose_issue", json!({"title": "t", "body": "b"})),
    ];
    for (name, args) in calls {
        let got = s.run(&facts, name, args).await;
        assert!(got["source"].is_string(), "{got}");
        assert_eq!(got["untrusted"], true, "{got}");
    }
}

#[test]
fn a_result_that_fits_is_left_alone() {
    let v = json!({"body": "words", "source": "test", "untrusted": true});
    assert_eq!(tools::fit(&v, v.to_string().len()), Some(v));
}

#[test]
fn a_cut_result_fits_ends_in_the_mark_and_says_so() {
    for wide in ["x", "\u{4e2d}", "\u{1f600}", "\"", "\\"] {
        let v = json!({
            "title": "short",
            "body": wide.repeat(4_000),
            "comments": [{"text": wide.repeat(1_000)}],
            "open": true,
            "n": 12,
            "source": "test",
            "untrusted": true,
        });
        for room in [1_000, 1_001, 2_500, 3_000] {
            let got = tools::fit(&v, room).unwrap();
            assert!(got.to_string().len() <= room, "{wide} {room}");
            assert!(got["cut"].is_string());
            assert_eq!(got["title"], "short", "the long texts go first");
            assert_eq!(got["open"], true);
            assert_eq!(got["n"], 12);
            assert_eq!(got["source"], "test");
            assert_eq!(got["untrusted"], true);
            assert!(got["body"].as_str().unwrap().ends_with('\u{2026}'));
            let comment = got["comments"][0]["text"].as_str().unwrap();
            assert!(comment.chars().count() > 50, "the last comments stay");
        }
    }
}

#[test]
fn the_room_is_used_about_fully() {
    let v = json!({"body": "x".repeat(50_000), "source": "test", "untrusted": true});
    let got = tools::fit(&v, 12_000).unwrap();
    assert!(got.to_string().len() > 11_990);
}

#[test]
fn a_result_with_too_little_room_is_not_cut() {
    let v = json!({"body": "x".repeat(50_000), "source": "test", "untrusted": true});
    assert_eq!(tools::fit(&v, READ_MIN_BYTES - 1), None);
    assert_eq!(tools::fit(&v, 0), None);
}

#[test]
fn a_small_result_fits_in_a_small_room() {
    let v = json!({"state": "open"});
    assert_eq!(tools::fit(&v, 20), Some(v));
}

#[test]
fn what_cannot_be_cut_small_enough_does_not_fit() {
    let many: Vec<u32> = (0..2_000).collect();
    let v = json!({"numbers": many});
    assert_eq!(tools::fit(&v, READ_MIN_BYTES), None);
    assert_eq!(tools::fit(&json!("x".repeat(5_000)), READ_MIN_BYTES), None);
}
