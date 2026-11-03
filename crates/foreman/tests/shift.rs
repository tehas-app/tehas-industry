use foreman::session::SYSTEM;
use foreman::shift::{HANDOVER_MAX, ShiftEnd, Why, cut, millwright, record, skills_commit};
use serde_json::Value;

fn end() -> ShiftEnd {
    ShiftEnd {
        why: Why::Hours,
        minutes: 480,
        peak: 54210,
        start_size: Some(19450),
    }
}

#[test]
fn cut_keeps_a_short_text() {
    assert_eq!(cut("in progress: #7"), "in progress: #7");
}

#[test]
fn cut_stops_at_the_cap() {
    let text = "a".repeat(HANDOVER_MAX + 1);
    assert_eq!(cut(&text).chars().count(), HANDOVER_MAX);
    let exact = "a".repeat(HANDOVER_MAX);
    assert_eq!(cut(&exact), exact);
}

#[test]
fn cut_never_splits_a_character() {
    let text = "\u{e4}".repeat(8001);
    assert_eq!(cut(&text), "\u{e4}".repeat(8000));
}

#[test]
fn a_record_is_one_line_of_json() {
    let line = record(&end(), 1_793_281_522, Some("line one\nline two"), None);
    assert!(!line.contains('\n'), "{line}");
    let v: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["ended"], 1_793_281_522);
    assert_eq!(v["minutes"], 480);
    assert_eq!(v["why"], "hours");
    assert_eq!(v["peak"], 54210);
    assert_eq!(v["start_size"], 19450);
    assert_eq!(v["handover"], "line one\nline two");
}

#[test]
fn a_record_without_a_handover_says_null() {
    let shift_end = ShiftEnd {
        why: Why::Context,
        start_size: None,
        ..end()
    };
    let v: Value = serde_json::from_str(&record(&shift_end, 1, None, None)).unwrap();
    assert_eq!(v["why"], "context");
    assert_eq!(v["start_size"], Value::Null);
    assert_eq!(v["handover"], Value::Null);
}

#[test]
fn the_handover_prompt_asks_for_each_part() {
    let p = millwright(8, 56000).handover_prompt;
    for part in [
        "in progress",
        "waiting for",
        "meant to do next",
        "has not answered",
        "not said again",
        "told you to do or not to do",
        "since the last hourly report",
        "memory",
        "finished",
        "matters most first",
    ] {
        assert!(p.contains(part), "no {part:?} in {p}");
    }
    assert!(p.contains(&HANDOVER_MAX.to_string()), "{p}");
    assert!(p.contains("Start no subagents"), "{p}");
    assert!(p.contains("read only by the next agent"), "{p}");
    assert!(!p.contains('\u{2014}'), "an em dash in {p}");
}

#[test]
fn the_first_prompt_allows_an_urgent_reply() {
    let p = millwright(8, 56000).first_prompt;
    assert!(p.contains("NOTHING_NEW"), "{p}");
    assert!(p.contains("urgent"), "{p}");
    assert!(p.contains("message from the administrator"), "{p}");
    assert!(p.contains("answer"), "{p}");
    assert!(!p.contains('\u{2014}'), "an em dash in {p}");
}

#[test]
fn the_first_prompt_asks_for_an_answer_to_each_held_message() {
    let p = millwright(8, 56000).first_prompt;
    assert!(p.contains("each"), "{p}");
    assert!(p.contains("under a line that says so"), "{p}");
    assert!(p.contains("do not answer them again"), "{p}");
    // A message held is never one `NOTHING_NEW` covers.
    assert!(p.contains("never `NOTHING_NEW`"), "{p}");
}

#[test]
fn the_numbers_come_from_the_settings() {
    let s = millwright(6, 72000);
    assert_eq!((s.hours, s.context_tokens), (6, 72000));
}

#[test]
fn system_says_the_chat_keeps_the_watch() {
    assert!(SYSTEM.contains("Never start `factory follow`"), "{SYSTEM}");
}

#[test]
fn system_says_how_to_regain_the_skill() {
    assert!(SYSTEM.contains("read the skill again"), "{SYSTEM}");
    assert!(SYSTEM.contains("handover"), "{SYSTEM}");
    assert!(SYSTEM.contains("predecessor"), "{SYSTEM}");
    assert!(!SYSTEM.contains("skill is loaded"), "{SYSTEM}");
}

#[test]
fn a_record_names_the_skills_of_its_shift() {
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let v: Value = serde_json::from_str(&record(&end(), 1, None, Some(commit))).unwrap();
    assert_eq!(v["skills"], commit);
    let v: Value = serde_json::from_str(&record(&end(), 1, None, None)).unwrap();
    assert_eq!(v["skills"], Value::Null);
}

#[test]
fn only_a_full_commit_counts_as_the_skills_commit() {
    let commit = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(
        skills_commit(&format!("{commit}\n")).as_deref(),
        Some(commit)
    );
    assert_eq!(skills_commit(""), None);
    assert_eq!(skills_commit("0123456"), None);
    assert_eq!(skills_commit(&commit.to_uppercase()), None);
    assert_eq!(skills_commit(&format!("x{commit}")), None);
}
