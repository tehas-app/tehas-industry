use workshop_sessions::{
    FromPi, HEAD_MAX, Kind, Line, QUIET, REPORT_PROMPT, ToPi, Turn, fold, parse, tool_call,
    tool_result,
};

const FIXTURE: &str = include_str!("../fixtures/pi-turn.jsonl");

fn turn_of(events: Vec<FromPi>) -> Turn {
    let mut turn = Turn::default();
    for e in events {
        turn.push(e);
    }
    turn
}

#[test]
fn fixture_turn_gives_one_millwright_line() {
    let mut turn = Turn::default();
    for line in FIXTURE.lines() {
        turn.push(parse(line));
    }
    let lines = turn.lines(7);
    let said: Vec<&Line> = lines
        .iter()
        .filter(|l| l.kind == Kind::Millwright)
        .collect();
    assert_eq!(said.len(), 1, "{lines:?}");
    assert_eq!(said[0].text, "It printed `hello-from-shell`.");
    assert_eq!(said[0].at, 7);
    for l in &lines {
        assert!(!l.text.contains("echo"), "the command shows: {l:?}");
        assert!(l.kind != Kind::Question, "{l:?}");
    }
    // The command's output is only in the reply, which quotes it; no other line holds it.
    let holding: Vec<&Line> = lines
        .iter()
        .filter(|l| l.text.contains("hello-from-shell") && l.kind != Kind::Millwright)
        .collect();
    assert!(holding.is_empty(), "{holding:?}");
}

#[test]
fn fixture_ends_on_settled_not_agent_end() {
    let ends: Vec<&str> = FIXTURE
        .lines()
        .filter(|l| matches!(parse(l), FromPi::TurnEnd))
        .collect();
    assert_eq!(ends.len(), 1);
    assert!(ends[0].contains("agent_settled"), "{}", ends[0]);
}

#[test]
fn fixture_thinking_is_not_text() {
    let text: String = FIXTURE
        .lines()
        .filter_map(|l| match parse(l) {
            FromPi::Text(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(text, "It printed `hello-from-shell`.");
}

#[test]
fn tool_start_names_issue() {
    let turn = turn_of(vec![FromPi::ToolStart(
        "{\"command\":\"scripts/factory history 943\"}".into(),
    )]);
    let lines = turn.lines(1);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].kind, Kind::Working);
    assert_eq!(lines[0].text, "Reading #943");
}

#[test]
fn tool_start_with_hash_number_wins() {
    let turn = turn_of(vec![FromPi::ToolStart(
        "{\"command\":\"gh issue comment 12 --body 'see #219'\"}".into(),
    )]);
    assert_eq!(turn.lines(1)[0].text, "Reading #219");
}

#[test]
fn tool_starts_give_one_working_line() {
    let turn = turn_of(vec![
        FromPi::ToolStart("{\"command\":\"scripts/factory status\"}".into()),
        FromPi::ToolStart("{\"command\":\"scripts/factory history 943\"}".into()),
        FromPi::Text("Done.".into()),
    ]);
    let lines = turn.lines(1);
    let working: Vec<&Line> = lines.iter().filter(|l| l.kind == Kind::Working).collect();
    assert_eq!(working.len(), 1);
    assert_eq!(working[0].text, "Reading #943");
}

#[test]
fn tool_start_without_issue_is_working() {
    let turn = turn_of(vec![FromPi::ToolStart(
        "{\"command\":\"scripts/factory status --flag -n 20\"}".into(),
    )]);
    assert_eq!(turn.lines(1)[0].text, "Working");
}

#[test]
fn the_system_prompt_names_the_quiet_word() {
    assert!(include_str!("../../src/system.md").contains(QUIET));
}

#[test]
fn the_system_prompt_says_how_to_write_the_report() {
    assert!(include_str!("../../src/system.md").contains(REPORT_PROMPT));
}

#[test]
fn a_quiet_turn_says_nothing() {
    for reply in [QUIET.to_string(), format!("`{QUIET}`.\n")] {
        let turn = turn_of(vec![FromPi::Text(reply)]);
        assert!(turn.lines(7).is_empty(), "{:?}", turn.lines(7));
    }
}

#[test]
fn a_quiet_turn_after_tools_shows_no_earlier_narration() {
    let turn = turn_of(vec![
        FromPi::Text("Let me check the factory.".into()),
        FromPi::ToolStart("{}".into()),
        FromPi::Text(QUIET.into()),
    ]);
    let lines = turn.lines(7);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].kind, Kind::Working);
}

#[test]
fn a_reply_that_only_mentions_the_word_is_shown() {
    let turn = turn_of(vec![FromPi::Text(format!("You asked about {QUIET}."))]);
    assert_eq!(turn.lines(7).len(), 1);
}

#[test]
fn narration_before_a_tool_is_not_the_reply() {
    let turn = turn_of(vec![
        FromPi::Text("Let me look.".into()),
        FromPi::ToolStart("{\"command\":\"scripts/factory status\"}".into()),
        FromPi::Text("All ".into()),
        FromPi::Text("quiet.".into()),
    ]);
    let lines = turn.lines(1);
    let said: Vec<&str> = lines
        .iter()
        .filter(|l| l.kind == Kind::Millwright)
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(said, vec!["All quiet."]);
}

#[test]
fn question_carries_links() {
    let turn = turn_of(vec![FromPi::Text(
        "Add tehas:ready on #219: https://github.com/acme/web/issues/219. Can you?".into(),
    )]);
    let lines = turn.lines(3);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].kind, Kind::Question);
    assert_eq!(
        lines[0].links,
        vec!["https://github.com/acme/web/issues/219"]
    );
}

#[test]
fn needs_you_is_a_question() {
    let turn = turn_of(vec![FromPi::Text(
        "This needs you: merge https://github.com/acme/web/pull/7 and \
         https://github.com/acme/web/pull/7, then https://github.com/acme/web/issues/8."
            .into(),
    )]);
    let lines = turn.lines(3);
    assert_eq!(lines[0].kind, Kind::Question);
    assert_eq!(
        lines[0].links,
        vec![
            "https://github.com/acme/web/pull/7",
            "https://github.com/acme/web/issues/8"
        ]
    );
}

/// A link counts by its number: what follows it is left out, and one whose
/// name or number the ports' reader does not take is no link.
#[test]
fn a_questions_links_are_the_plain_pages_of_their_items() {
    let turn = turn_of(vec![FromPi::Text(
        "Read https://github.com/acme/web/pull/7/files, \
         https://github.com/acme/web/issues/8#issuecomment-1, \
         https://github.com/acme/web/pull/7 and https://github.com/acme/web/pull/09, \
         https://github.com/acme/web/tree/5 or https://github.com/../web/pull/6?"
            .into(),
    )]);
    let lines = turn.lines(3);
    assert_eq!(lines[0].kind, Kind::Question);
    assert_eq!(
        lines[0].links,
        vec![
            "https://github.com/acme/web/pull/7",
            "https://github.com/acme/web/issues/8"
        ]
    );
}

#[test]
fn a_statement_is_not_a_question() {
    let turn = turn_of(vec![FromPi::Text(
        "Merged https://github.com/acme/web/pull/7 is in.".into(),
    )]);
    let lines = turn.lines(3);
    assert_eq!(lines[0].kind, Kind::Millwright);
    assert!(lines[0].links.is_empty());
}

#[test]
fn jobs_status_parses() {
    let line = r#"{"type":"extension_ui_request","id":"u1","method":"setStatus","statusKey":"pi-rukas-jobs","statusText":"2"}"#;
    assert!(matches!(parse(line), FromPi::Jobs(2)));
    let cleared = r#"{"type":"extension_ui_request","id":"u2","method":"setStatus","statusKey":"pi-rukas-jobs"}"#;
    assert!(matches!(parse(cleared), FromPi::Jobs(0)));
    let other = r#"{"type":"extension_ui_request","id":"u3","method":"setStatus","statusKey":"my-ext","statusText":"2"}"#;
    assert!(matches!(parse(other), FromPi::Other));
    let garbled = r#"{"type":"extension_ui_request","id":"u4","method":"setStatus","statusKey":"pi-rukas-jobs","statusText":"two"}"#;
    assert!(matches!(parse(garbled), FromPi::Other));
}

#[test]
fn junk_is_other() {
    assert!(matches!(parse("not json"), FromPi::Other));
    assert!(matches!(parse(""), FromPi::Other));
    assert!(matches!(
        parse(r#"{"type":"agent_end","messages":[]}"#),
        FromPi::Other
    ));
}

#[test]
fn wire_escapes() {
    for (msg, kind) in [
        (ToPi::Prompt("a\"b\nc".into()), "prompt"),
        (ToPi::Steer("a\"b\nc".into()), "steer"),
    ] {
        let wire = msg.wire();
        assert!(!wire.contains('\n'), "one line: {wire}");
        let back: serde_json::Value = serde_json::from_str(&wire).unwrap();
        assert_eq!(back["type"], kind);
        assert_eq!(back["message"], "a\"b\nc");
    }
}

#[test]
fn wire_keeps_unicode_separators_inside_one_line() {
    let wire = ToPi::Prompt("a\u{2028}b".into()).wire();
    let back: serde_json::Value = serde_json::from_str(&wire).unwrap();
    assert_eq!(back["message"], "a\u{2028}b");
}

#[test]
fn fold_counts() {
    let three: Vec<String> = vec!["a".into(), "b".into(), "c".into()];
    let line = fold(&three, 9).unwrap();
    assert_eq!(line.kind, Kind::Folded);
    assert_eq!(line.text, "3 events, nothing to act on");
    assert_eq!(line.at, 9);
    assert_eq!(
        fold(&["a".into()], 9).unwrap().text,
        "1 event, nothing to act on"
    );
    assert!(fold(&[], 9).is_none());
}

#[test]
fn kind_is_lower_case_on_the_wire() {
    let line = Line {
        kind: Kind::Question,
        text: "x".into(),
        links: vec![],
        at: 1,
        from: None,
    };
    let v = serde_json::to_value(&line).unwrap();
    assert_eq!(v["kind"], "question");
}

fn said(turn: &Turn) -> Vec<String> {
    turn.lines(1)
        .into_iter()
        .filter(|l| matches!(l.kind, Kind::Millwright | Kind::Question))
        .map(|l| l.text)
        .collect()
}

#[test]
fn a_new_assistant_message_starts_a_new_reply() {
    let turn = turn_of(vec![
        FromPi::Text("All quiet.".into()),
        FromPi::MessageStart,
        FromPi::Text("Yes, I will look at #6.".into()),
    ]);
    assert_eq!(said(&turn), vec!["Yes, I will look at #6."]);
}

#[test]
fn only_an_assistant_message_start_is_a_boundary() {
    let assistant = r#"{"type":"message_start","message":{"role":"assistant","content":[]}}"#;
    assert!(matches!(parse(assistant), FromPi::MessageStart));
    for role in ["user", "system", "toolResult"] {
        let other = format!(r#"{{"type":"message_start","message":{{"role":"{role}"}}}}"#);
        assert!(matches!(parse(&other), FromPi::Other), "{role}");
    }
}

#[test]
fn a_retried_message_replaces_the_failed_partial_one() {
    // pi's docs/json.md: a provider error part way through, then auto_retry.
    let records = [
        r#"{"type":"message_start","message":{"role":"assistant","content":[]}}"#,
        r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"It print"}}"#,
        r#"{"type":"message_end","message":{"role":"assistant","stopReason":"error","errorMessage":"529 overloaded"}}"#,
        r#"{"type":"auto_retry_start","attempt":1,"maxAttempts":3,"delayMs":2000,"errorMessage":"529 overloaded"}"#,
        r#"{"type":"message_start","message":{"role":"assistant","content":[]}}"#,
        r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"It printed "}}"#,
        r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"`hello`."}}"#,
        r#"{"type":"message_end","message":{"role":"assistant","stopReason":"stop"}}"#,
        r#"{"type":"auto_retry_end","success":true,"attempt":2}"#,
        r#"{"type":"agent_settled"}"#,
    ];
    let mut turn = Turn::default();
    for r in records {
        turn.push(parse(r));
    }
    assert_eq!(said(&turn), vec!["It printed `hello`."]);
}

#[test]
fn an_empty_assistant_message_keeps_the_last_reply() {
    let turn = turn_of(vec![
        FromPi::MessageStart,
        FromPi::Text("All quiet.".into()),
        FromPi::MessageStart,
    ]);
    assert_eq!(said(&turn), vec!["All quiet."]);
}

#[test]
fn queue_update_gives_the_steering_left() {
    let left = r#"{"type":"queue_update","steering":["prioritize #2"],"followUp":[]}"#;
    assert_eq!(parse(left), FromPi::Steering(vec!["prioritize #2".into()]));
    let none = r#"{"type":"queue_update","steering":[],"followUp":["later"]}"#;
    assert_eq!(parse(none), FromPi::Steering(Vec::new()));
}

fn reading(role: &str, stop: &str, usage: &str) -> String {
    format!(
        r#"{{"type":"message_end","message":{{"role":"{role}","stopReason":"{stop}","usage":{usage}}}}}"#
    )
}

#[test]
fn a_reading_is_the_total() {
    let usage = r#"{"input":1668,"output":42,"cacheRead":38,"cacheWrite":0,"totalTokens":1748}"#;
    assert_eq!(
        parse(&reading("assistant", "stop", usage)),
        FromPi::Context(1748)
    );
}

#[test]
fn a_reading_falls_back_to_the_sum() {
    let zero = r#"{"input":1000,"output":50,"cacheRead":29000,"cacheWrite":0,"totalTokens":0}"#;
    assert_eq!(
        parse(&reading("assistant", "stop", zero)),
        FromPi::Context(30050)
    );
    let absent = r#"{"input":1000,"output":50,"cacheRead":28000,"cacheWrite":1000}"#;
    assert_eq!(
        parse(&reading("assistant", "toolUse", absent)),
        FromPi::Context(30050)
    );
}

#[test]
fn a_reading_skips_zero_error_and_aborted() {
    let none = r#"{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"totalTokens":0}"#;
    let some = r#"{"input":10,"output":5,"cacheRead":0,"cacheWrite":0,"totalTokens":15}"#;
    assert_eq!(parse(&reading("assistant", "stop", none)), FromPi::Other);
    assert_eq!(parse(&reading("assistant", "error", some)), FromPi::Other);
    assert_eq!(parse(&reading("assistant", "aborted", some)), FromPi::Other);
}

#[test]
fn only_the_assistant_gives_a_reading() {
    let some = r#"{"input":10,"output":5,"cacheRead":0,"cacheWrite":0,"totalTokens":15}"#;
    assert_eq!(parse(&reading("user", "stop", some)), FromPi::Other);
    assert_eq!(parse(&reading("system", "stop", some)), FromPi::Other);
}

#[test]
fn the_fixture_gives_its_readings() {
    let readings: Vec<u64> = FIXTURE
        .lines()
        .filter_map(|l| match parse(l) {
            FromPi::Context(n) => Some(n),
            _ => None,
        })
        .collect();
    assert_eq!(readings, vec![1710, 1748]);
}

#[test]
fn reply_is_the_last_thing_said() {
    let turn = turn_of(vec![
        FromPi::Text("Let me look.".into()),
        FromPi::ToolStart("{}".into()),
        FromPi::Text("  The answer.\n".into()),
        FromPi::MessageStart,
        FromPi::Text("  ".into()),
    ]);
    assert_eq!(turn.reply(), Some("The answer."));
    let quiet = turn_of(vec![FromPi::Text(QUIET.into())]);
    assert_eq!(quiet.reply(), Some(QUIET));
    assert_eq!(Turn::default().reply(), None);
    assert_eq!(turn_of(vec![FromPi::Text(" \n".into())]).reply(), None);
}

#[test]
fn a_turn_with_a_reading_gives_the_same_lines() {
    let with = turn_of(vec![FromPi::Text("Done.".into()), FromPi::Context(30050)]);
    let without = turn_of(vec![FromPi::Text("Done.".into())]);
    assert_eq!(with.lines(7), without.lines(7));
}

#[test]
fn a_read_of_a_skill_file_is_named_from_the_skills_folder() {
    let skills = std::path::Path::new("/home/m/.pi/agent/skills");
    let read = |tool: &str, path: &str| {
        serde_json::json!({
            "type": "tool_execution_start", "toolName": tool, "args": {"path": path},
        })
        .to_string()
    };
    let path = "/home/m/.pi/agent/skills/millwright/SKILL.md";
    assert_eq!(
        workshop_sessions::skill_read(&read("read", path), skills).as_deref(),
        Some("millwright/SKILL.md"),
    );
    let other_name = r#"{"type":"tool_execution_start","toolName":"read",
        "args":{"file_path":"/home/m/.pi/agent/skills/a/b.md"}}"#;
    assert_eq!(
        workshop_sessions::skill_read(other_name, skills).as_deref(),
        Some("a/b.md"),
    );
    assert_eq!(
        workshop_sessions::skill_read(&read("bash", path), skills),
        None
    );
    assert_eq!(
        workshop_sessions::skill_read(&read("read", "/etc/passwd"), skills),
        None
    );
    assert_eq!(
        workshop_sessions::skill_read(&read("read", "/home/m/.pi/agent/skills/../x"), skills),
        None,
    );
    assert_eq!(
        workshop_sessions::skill_read(&read("read", "/home/m/.pi/agent/skills"), skills),
        None,
    );
    assert_eq!(
        workshop_sessions::skill_read("tool_execution_start, not json", skills),
        None,
    );
}

#[test]
fn the_fixture_tool_call_pairs_start_and_end() {
    let starts: Vec<_> = FIXTURE
        .lines()
        .filter_map(workshop_sessions::tool_call)
        .collect();
    let ends: Vec<_> = FIXTURE
        .lines()
        .filter_map(workshop_sessions::tool_result)
        .collect();
    assert_eq!(
        starts,
        vec![(
            "call_6755cf6422d94b81937c6527".to_string(),
            "echo hello-from-shell".to_string()
        )]
    );
    assert_eq!(
        ends,
        vec![(
            "call_6755cf6422d94b81937c6527".to_string(),
            "bash".to_string(),
            17
        )]
    );
}

#[test]
fn a_tool_head_is_the_first_line_or_the_path_cut_to_the_cap() {
    let bash = r#"{"type":"tool_execution_start","toolCallId":"a","toolName":"bash","args":{"command":"gh issue list\n--limit 5"}}"#;
    assert_eq!(tool_call(bash), Some(("a".into(), "gh issue list".into())));
    let read = r#"{"type":"tool_execution_start","toolCallId":"b","toolName":"read","args":{"path":"/s/parks.md"}}"#;
    assert_eq!(tool_call(read), Some(("b".into(), "/s/parks.md".into())));
    let other = r#"{"type":"tool_execution_start","toolCallId":"c","toolName":"grep","args":{"pattern":"x"}}"#;
    assert_eq!(
        tool_call(other),
        Some(("c".into(), r#"{"pattern":"x"}"#.into()))
    );
    let long = format!(
        r#"{{"type":"tool_execution_start","toolCallId":"d","toolName":"bash","args":{{"command":"{}"}}}}"#,
        "\u{e4}".repeat(HEAD_MAX + 3)
    );
    let (_, head) = tool_call(&long).unwrap();
    assert_eq!(head, "\u{e4}".repeat(HEAD_MAX));
}

#[test]
fn a_tool_call_head_leaves_out_a_leading_cd() {
    let head = |command: &str| {
        let raw = serde_json::json!({
            "type": "tool_execution_start", "toolCallId": "a", "toolName": "bash",
            "args": {"command": command},
        })
        .to_string();
        tool_call(&raw).unwrap().1
    };
    assert_eq!(
        head("cd /home/m/.pi/agent/skills/millwright && MW_FACTORY=tehas scripts/factory status"),
        "MW_FACTORY=tehas scripts/factory status"
    );
    assert_eq!(
        head("cd /a; cd b && scripts/industry status"),
        "scripts/industry status"
    );
    assert_eq!(head("cd /a ; gh pr list"), "gh pr list");
    // A cd with nothing after it, or a word that only starts with cd, stays.
    assert_eq!(head("cd /a"), "cd /a");
    assert_eq!(head("cd /a &&"), "cd /a &&");
    assert_eq!(head("cdx /a && ls"), "cdx /a && ls");
    assert_eq!(head("cd /a || ls"), "cd /a || ls");
}

#[test]
fn a_tool_result_counts_the_text_of_every_part() {
    let end = r#"{"type":"tool_execution_end","toolCallId":"a","toolName":"read","result":{"content":[{"type":"text","text":"abc"},{"type":"image","data":"zzzz"},{"type":"text","text":"ä"}]}}"#;
    assert_eq!(tool_result(end), Some(("a".into(), "read".into(), 5)));
    // Not an end, or an end with no id to pair it by.
    assert_eq!(
        tool_result(r#"{"type":"tool_execution_update","toolCallId":"a"}"#),
        None
    );
    assert_eq!(
        tool_result(r#"{"type":"tool_execution_end","result":"TAIL"}"#),
        None
    );
}

#[test]
fn a_held_command_is_a_guard_hold() {
    let held = r#"{"type":"tool_execution_end","toolCallId":"c1","toolName":"bash","result":{"content":[{"type":"text","text":"command held (not a merge): a `body-indirect` shape: a forge/HTTP request reads its body from a file"}]},"isError":true}"#;
    assert!(workshop_sessions::guard_hold(held));
}

#[test]
fn a_refused_merge_or_a_result_that_quotes_a_hold_is_not_one() {
    // The guard read this one: a merge it refused is not a lost read.
    let refused = r#"{"type":"tool_execution_end","toolCallId":"c1","toolName":"bash","result":{"content":[{"type":"text","text":"merge refused: the review ledger has no passing entry"}]},"isError":true}"#;
    assert!(!workshop_sessions::guard_hold(refused));
    // A command that ran and printed the words, say a grep of a log.
    let printed = r#"{"type":"tool_execution_end","toolCallId":"c2","toolName":"bash","result":{"content":[{"type":"text","text":"journal: command held (not a merge)"}]},"isError":false}"#;
    assert!(!workshop_sessions::guard_hold(printed));
    let start = r#"{"type":"tool_execution_start","toolCallId":"c3","toolName":"bash","args":{"command":"echo command held (not a merge)"}}"#;
    assert!(!workshop_sessions::guard_hold(start));
    assert!(!workshop_sessions::guard_hold(
        "command held (not a merge) tool_execution_end"
    ));
}

#[test]
fn responses_read_as_the_session_reads_them() {
    use workshop_sessions::rpc::{Command, Response, response, streaming};

    let took = response(r#"{"type":"response","command":"prompt","success":true}"#).unwrap();
    assert_eq!(
        took,
        Response {
            command: Command::Prompt,
            success: Some(true),
            handled: false
        }
    );
    assert!(took.took() && !took.refused() && !took.handled_prompt());

    let refused = response(r#"{"type":"response","command":"prompt","success":false}"#).unwrap();
    assert!(refused.refused() && !refused.took() && !refused.answers_steer());

    let queued = response(r#"{"type":"response","command":"steer","success":true}"#).unwrap();
    assert!(queued.took() && queued.answers_steer() && !queued.steer_refused());

    let dropped = response(r#"{"type":"response","command":"steer","success":false}"#).unwrap();
    assert!(dropped.answers_steer() && dropped.steer_refused() && !dropped.took());

    let handled = response(
        r#"{"type":"response","command":"prompt","success":true,"data":{"disposition":"handled"}}"#,
    )
    .unwrap();
    assert!(handled.handled_prompt() && handled.took());

    // A response that says no success is neither taken nor refused.
    let silent = response(r#"{"type":"response","command":"prompt"}"#).unwrap();
    assert!(!silent.took() && !silent.refused());

    let other = response(r#"{"type":"response","command":"abort","success":true}"#).unwrap();
    assert_eq!(other.command, Command::Other);
    assert!(!other.took() && !other.answers_steer());

    assert_eq!(response(r#"{"type":"agent_settled"}"#), None);
    assert_eq!(response("not json"), None);

    assert!(streaming(r#"{"type":"message_update"}"#));
    assert!(streaming(r#"{"type":"tool_execution_update"}"#));
    assert!(!streaming(r#"{"type":"message_end"}"#));
    assert!(!streaming("not json"));
}
