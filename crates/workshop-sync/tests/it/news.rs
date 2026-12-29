use serde_json::{Value, json};
use workshop_sync::{News, REPEAT_WINDOW};

const HELD: &str = "skip #1190: parked, its body unchanged";

fn event(kind: &str, text: &str) -> Value {
    json!({"kind": kind, "text": text})
}

#[test]
fn a_line_every_poll_repeats_is_news_once() {
    let mut news = News::default();
    let held = event("skip", HELD);
    assert!(news.is_news(&held, 0));
    for poll in 1..=500 {
        assert!(!news.is_news(&held, poll * 120), "poll {poll}");
    }
}

#[test]
fn a_changed_line_is_news() {
    let mut news = News::default();
    assert!(news.is_news(&event("wait", "holding: 7 cycles are running"), 0));
    assert!(news.is_news(&event("wait", "holding: 6 cycles are running"), 120));
}

#[test]
fn a_line_gone_for_the_window_is_news_again() {
    let mut news = News::default();
    let held = event("skip", HELD);
    assert!(news.is_news(&held, 0));
    assert!(!news.is_news(&held, REPEAT_WINDOW - 1));
    assert!(news.is_news(&held, 2 * REPEAT_WINDOW));
}

#[test]
fn every_routine_kind_is_held_to_once() {
    for kind in ["skip", "wait", "drop", "tidy", "refresh", "warn"] {
        let mut news = News::default();
        assert!(news.is_news(&event(kind, "the same line"), 0), "{kind}");
        assert!(!news.is_news(&event(kind, "the same line"), 120), "{kind}");
    }
}

#[test]
fn what_must_be_acted_on_is_always_news() {
    let mut news = News::default();
    for e in [
        event("done", "done #7: parked"),
        event("start", "start #7"),
        event("error", "ERROR: the poll could not read GitHub"),
        event("refresh", "refresh of #7 failed"),
    ] {
        assert!(news.is_news(&e, 0), "{e}");
        assert!(news.is_news(&e, 120), "{e}");
    }
}

#[test]
fn an_event_it_cannot_read_is_news() {
    let mut news = News::default();
    for e in [
        json!({"kind": "cycle.ended", "text": "a kind this chat does not know"}),
        json!({"kind": "skip"}),
        json!({"text": "no kind"}),
    ] {
        assert!(news.is_news(&e, 0), "{e}");
        assert!(news.is_news(&e, 120), "{e}");
    }
}

#[test]
fn the_same_text_of_another_kind_is_not_a_repeat() {
    let mut news = News::default();
    assert!(news.is_news(&event("skip", "the same line"), 0));
    assert!(news.is_news(&event("wait", "the same line"), 120));
}

/// However many lines a factory makes up, what is kept of them has a bound, and
/// a line past it is news.
#[test]
fn many_lines_cost_a_bounded_time_and_the_rest_is_news() {
    let mut news = News::default();
    let began = std::time::Instant::now();
    for n in 0..50_000 {
        assert!(news.is_news(&event("skip", &n.to_string()), 0));
    }
    assert!(began.elapsed() < std::time::Duration::from_secs(5));
    assert!(!news.is_news(&event("skip", "7"), 1), "it is known");
    assert!(news.is_news(&event("skip", "49999"), 1), "it is not kept");
    assert!(news.is_news(&event("skip", "new"), REPEAT_WINDOW));
    assert!(!news.is_news(&event("skip", "new"), REPEAT_WINDOW + 1));
}
