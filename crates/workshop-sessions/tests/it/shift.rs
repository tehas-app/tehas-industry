use std::collections::BTreeMap;

use serde_json::Value;
use workshop_sessions::{
    FIRST_TOOLS, HANDOVER_MAX, SYSTEM, ShiftEnd, ToolSize, Why, cut, keep_largest, millwright,
    record, skill_repos, skills_commit,
};

fn end() -> ShiftEnd {
    ShiftEnd {
        why: Why::Hours,
        minutes: 480,
        peak: 54210,
        start_size: Some(19450),
        first_size: Some(15200),
        first_tools: vec![
            ToolSize {
                tool: "bash".into(),
                head: "factory status --json".into(),
                bytes: 41000,
            },
            ToolSize {
                tool: "read".into(),
                head: "/skills/millwright/references/parks.md".into(),
                bytes: 23000,
            },
        ],
    }
}

fn size(bytes: u64) -> ToolSize {
    ToolSize {
        tool: "bash".into(),
        head: format!("cat {bytes}"),
        bytes,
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
    let line = record(
        &end(),
        1_793_281_522,
        Some("line one\nline two"),
        None,
        &BTreeMap::new(),
    );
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
fn a_record_names_what_filled_the_context_before_the_first_pass_ended() {
    let v: Value = serde_json::from_str(&record(&end(), 1, None, None, &BTreeMap::new())).unwrap();
    assert_eq!(v["first_size"], 15200);
    assert_eq!(
        v["first_tools"],
        serde_json::json!([
            {"tool": "bash", "head": "factory status --json", "bytes": 41000},
            {"tool": "read", "head": "/skills/millwright/references/parks.md", "bytes": 23000},
        ])
    );
}

#[test]
fn keep_largest_keeps_the_largest_in_order() {
    let mut kept = Vec::new();
    for bytes in [5, 90, 1, 40, 90, 7, 60, 2] {
        keep_largest(&mut kept, size(bytes));
    }
    let bytes: Vec<u64> = kept.iter().map(|t| t.bytes).collect();
    assert_eq!(bytes, vec![90, 90, 60, 40, 7]);
    assert_eq!(kept.len(), FIRST_TOOLS);
}

#[test]
fn keep_largest_drops_one_smaller_than_all_kept() {
    let mut kept: Vec<ToolSize> = (10..15).map(size).collect::<Vec<_>>();
    kept.reverse();
    let before = kept.clone();
    keep_largest(&mut kept, size(3));
    assert_eq!(kept, before);
}

#[test]
fn a_record_without_a_handover_says_null() {
    let shift_end = ShiftEnd {
        why: Why::Context,
        start_size: None,
        first_size: None,
        first_tools: Vec::new(),
        ..end()
    };
    let v: Value =
        serde_json::from_str(&record(&shift_end, 1, None, None, &BTreeMap::new())).unwrap();
    assert_eq!(v["why"], "context");
    assert_eq!(v["start_size"], Value::Null);
    assert_eq!(v["first_size"], Value::Null);
    assert_eq!(v["first_tools"], serde_json::json!([]));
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
    let v: Value =
        serde_json::from_str(&record(&end(), 1, None, Some(commit), &BTreeMap::new())).unwrap();
    assert_eq!(v["skills"], commit);
    let v: Value = serde_json::from_str(&record(&end(), 1, None, None, &BTreeMap::new())).unwrap();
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

#[test]
fn a_record_names_the_commit_of_each_skills_repository_beside_the_releases() {
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let theirs = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";
    let repos = BTreeMap::from([("acme/skills".to_owned(), theirs.to_owned())]);
    let v: Value = serde_json::from_str(&record(&end(), 1, None, Some(commit), &repos)).unwrap();
    assert_eq!(v["skills"], commit);
    assert_eq!(v["skill_repos"]["acme/skills"], theirs);
    let v: Value = serde_json::from_str(&record(&end(), 1, None, None, &BTreeMap::new())).unwrap();
    assert_eq!(v["skill_repos"], serde_json::json!({}));
}

#[test]
fn only_a_full_commit_counts_for_a_skills_repository() {
    let theirs = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";
    let text = format!(
        "# record\nacme/skills {theirs} v1.0.0 deploy\n\
         other/short 3f2a9c1 v1.0.0 tidy\n\
         other/upper {} v1.0.0 tidy\n",
        theirs.to_uppercase()
    );
    assert_eq!(
        skill_repos(&text),
        BTreeMap::from([("acme/skills".to_owned(), theirs.to_owned())])
    );
    assert!(skill_repos("").is_empty());
}

/// A session runs as the agent's own user, which holds no gate to
/// industry's host (DS2 3.6): the rules send it to none, and say that
/// draining, undraining and freeing the disk are a person's on the host.
#[test]
fn the_rules_send_no_session_to_industrys_gate() {
    for gone in ["ssh gate", "scripts/factory clean", "MW_GATE"] {
        assert!(!SYSTEM.contains(gone), "{gone}");
    }
    for said in ["holds no gate", "industry factory drain <project>"] {
        assert!(SYSTEM.contains(said), "{said}");
    }
}

/// A session has no internet, and says so to a person who asks it to look
/// something up, and where an audit or a remanufacture runs instead.
#[test]
fn the_rules_say_what_a_session_answers_about_the_web() {
    let rules = SYSTEM.split_whitespace().collect::<Vec<_>>().join(" ");
    for said in [
        "This session has no internet.",
        "I can't open the web from this chat",
        "Not in the workshop's chat: its sessions have no internet. Run it on a machine of yours.",
    ] {
        assert!(rules.contains(said), "{said}");
    }
    for skill in ["millwright-audit", "millwright-remanufacture"] {
        let at = format!(
            "{}/../../skills/{skill}/SKILL.md",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(at).unwrap();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            text.contains("no internet in the workshop's chat"),
            "{skill}"
        );
    }
}
