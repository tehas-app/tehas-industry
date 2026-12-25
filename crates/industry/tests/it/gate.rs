//! `industry millwright-gate`: the forced command the chat reaches the host
//! through. It allows status, usage, drain, undrain, and the disk's read and
//! clean of the chat's factories, and refuses everything else, before anything
//! touches a machine.

use std::path::{Path, PathBuf};
use std::process;

use chrono::{DateTime, Utc};
use factory_api::ChatHost;
use factory_api::factory::Choice;
use gateway::records::{Record, Tokens};
use gateway::usage::Usage;
use industry::gate::{Gated, parse};
use provision::Incus;
use provision::layout::Layout;
use provision::layout::units;
use testing::TestDir;

fn chat() -> settings::Workshop {
    settings::Workshop {
        listen: "0.0.0.0:8490".parse().unwrap(),
        factories: vec!["acme-web".to_owned()],
        pass_minutes: 10,
        shift_hours: settings::SHIFT_HOURS_DEFAULT,
        shift_context_tokens: settings::SHIFT_CONTEXT_TOKENS_DEFAULT,
        model: "qwen3.8-flash-next".to_owned(),
        pool: "main".to_owned(),
        vision_model: None,
        public_text: false,
        url: None,
        tickets: settings::Tickets::Labels,
        annexes: Vec::new(),
        senders: Default::default(),
    }
}

#[test]
fn gate_allows_three_commands() {
    let c = chat();
    assert_eq!(parse("status --json", &c), Ok(Gated::Status));
    assert_eq!(
        parse("factory drain acme-web", &c),
        Ok(Gated::Drain("acme-web".to_owned()))
    );
    assert_eq!(
        parse("factory undrain acme-web", &c),
        Ok(Gated::Undrain("acme-web".to_owned()))
    );
}

#[test]
fn gate_allows_the_hold_note_of_a_factory_of_workshop_only() {
    let c = chat();
    assert_eq!(
        parse("factory hold acme-web", &c),
        Ok(Gated::Hold("acme-web".to_owned()))
    );
    assert!(parse("factory hold other", &c).is_err());
    assert!(parse("factory hold acme-web --all", &c).is_err());
}

#[test]
fn gate_allows_the_token_totals() {
    assert_eq!(
        parse("usage --json acme-web", &chat()),
        Ok(Gated::Usage("acme-web".to_owned()))
    );
}

#[test]
fn gate_refuses_a_usage_of_no_factory_or_of_another() {
    // The verb answers for one factory's settings only, so it names one: a
    // bare `usage --json` would print every factory the host holds, and one
    // of them is not the caller's to ask about.
    for command in [
        "usage --json",
        "usage",
        "usage --json other",
        "usage acme-web",
    ] {
        let e = parse(command, &chat()).unwrap_err();
        assert!(e.contains("refused"), "{command}: {e}");
    }
}

#[test]
fn gate_allows_the_live_seconds() {
    assert_eq!(parse("live --json", &chat()), Ok(Gated::Live));
    assert!(parse("live", &chat()).is_err());
    assert!(parse("live --json --follow", &chat()).is_err());
}

#[test]
fn gate_live_prints_a_line_a_second_and_ends_when_the_reader_goes() {
    use std::io::BufRead;
    let h = host();
    let mut tokens = vec![0u64; 300];
    tokens[299] = 5;
    let live = format!(
        r#"{{"at":"{}","in_flight":[],"seconds":{{"end":"2026-11-01T12:00:04Z","rows":[{{"caller":"acme-web","pool":"main","model":"m","tokens":{}}}]}}}}"#,
        Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        serde_json::to_string(&tokens).unwrap()
    );
    std::fs::write(h.gateway().join("live.json"), live).unwrap();
    let (bin, journal) = fake_bin(&h.d);
    let mut child = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .env("PATH", on_path(&bin))
        .arg("millwright-gate")
        .arg("--repo")
        .arg(&h.repo)
        .arg("--state")
        .arg(&h.state)
        .env("SSH_ORIGINAL_COMMAND", "live --json")
        .stdout(process::Stdio::piped())
        .stderr(process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    for _ in 0..2 {
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let v: serde_json::Value = serde_json::from_str(&line).expect(&line);
        assert_eq!(v["seconds"]["rows"][0]["factory"], "acme-web", "{line}");
        assert_eq!(v["seconds"]["rows"][0]["tokens"][299], 5);
    }
    // The reader goes: the next write fails and the gate ends on its own.
    drop(out);
    let status = child.wait().unwrap();
    assert!(status.success(), "{status}");
    let mut err = String::new();
    std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut err).unwrap();
    assert!(err.contains("the reader went away"), "{err}");
    let written = std::fs::read_to_string(&journal).unwrap();
    let lines = journal_lines(&written);
    assert_eq!(lines.len(), 2, "{written}");
    assert_eq!(lines[0], r#""live --json": started"#);
    assert!(lines[1].contains("the reader went away"), "{written}");
}

#[test]
fn gate_allows_a_read_of_the_factory_api() {
    assert_eq!(
        parse("factory api acme-web", &chat()),
        Ok(Gated::Api("acme-web".to_owned()))
    );
}

#[test]
fn gate_allows_the_disk_read_and_the_cleaner() {
    let c = chat();
    let name = "acme-web".to_owned();
    assert_eq!(
        parse("factory disk acme-web", &c),
        Ok(Gated::Disk {
            name: name.clone(),
            full: false
        })
    );
    assert_eq!(
        parse("factory disk acme-web --full", &c),
        Ok(Gated::Disk {
            name: name.clone(),
            full: true
        })
    );
    assert_eq!(
        parse("factory clean acme-web", &c),
        Ok(Gated::Clean {
            name: name.clone(),
            dry_run: false
        })
    );
    assert_eq!(
        parse("factory clean acme-web --dry-run", &c),
        Ok(Gated::Clean {
            name,
            dry_run: true
        })
    );
}

#[test]
fn gate_allows_the_history_of_a_factory() {
    assert_eq!(
        parse("factory history acme-web", &chat()),
        Ok(Gated::History("acme-web".to_owned()))
    );
}

#[test]
fn gate_allows_a_factory_status_and_one_tickets_history() {
    let c = chat();
    assert_eq!(
        parse("factory status acme-web", &c),
        Ok(Gated::FactoryStatus("acme-web".to_owned()))
    );
    assert_eq!(
        parse("factory history acme-web --issue 398", &c),
        Ok(Gated::IssueHistory {
            name: "acme-web".to_owned(),
            issue: 398
        })
    );
    assert_eq!(
        parse("factory history acme-web --issue 999999999", &c),
        Ok(Gated::IssueHistory {
            name: "acme-web".to_owned(),
            issue: 999_999_999
        })
    );
}

#[test]
fn gate_allows_the_plugin_skills_of_each_chat_host_only() {
    use factory_api::ChatHost;
    let c = chat();
    for (word, chat) in [
        ("obeya", ChatHost::Obeya),
        ("wizard", ChatHost::Wizard),
        ("assistant", ChatHost::Assistant),
    ] {
        assert_eq!(
            parse(&format!("factory plugin-skills acme-web --chat {word}"), &c),
            Ok(Gated::PluginSkills {
                name: "acme-web".to_owned(),
                chat
            })
        );
    }
    for command in [
        "factory plugin-skills acme-web --chat landing",
        "factory plugin-skills acme-web --chat Wizard",
        "factory plugin-skills acme-web --chat ",
        "factory plugin-skills acme-web --chat",
        "factory plugin-skills acme-web",
        "factory plugin-skills acme-web --chat wizard --json",
        "factory plugin-skills acme-web wizard",
        "factory plugin-skills --chat wizard acme-web",
        "factory plugin-skills other --chat wizard",
    ] {
        assert!(parse(command, &c).is_err(), "{command:?} was taken");
    }
}

/// The answer to a ticket's question: an issue, a choice word of
/// `factory_api::factory::Choice` and the account it is for, or `--text -`
/// for words on standard input, never beside a choice and never a file.
/// Nothing else.
#[test]
fn gate_allows_an_answer_to_a_question_of_a_factory_of_workshop_only() {
    use factory_api::factory::{AnswerAsk, Choice};
    let c = chat();
    for (word, choice) in [
        ("retry", Choice::Retry),
        ("retry-text", Choice::RetryText),
        ("park", Choice::Park),
        ("option:3", Choice::Option(3)),
        ("update", Choice::Update),
        ("end", Choice::End),
    ] {
        assert_eq!(
            parse(&format!("factory answer acme-web 12 {word} --by jules"), &c),
            Ok(Gated::Answer {
                name: "acme-web".to_owned(),
                ask: AnswerAsk::new(12, choice, "jules").unwrap(),
            })
        );
    }
    assert_eq!(
        parse("factory answer acme-web 12 --text - --by jules", &c),
        Ok(Gated::AnswerWords {
            name: "acme-web".to_owned(),
            issue: 12,
            by: "jules".to_owned(),
        })
    );
    for command in [
        "factory answer other 12 retry --by jules",
        "factory answer acme-web 0 retry --by jules",
        "factory answer acme-web 012 retry --by jules",
        "factory answer acme-web 12 Retry --by jules",
        "factory answer acme-web 12 option:0 --by jules",
        "factory answer acme-web 12 option:21 --by jules",
        "factory answer acme-web 12 text --by jules",
        "factory answer acme-web 12 --text /tmp/a --by jules",
        "factory answer acme-web 12 --text - --by -jules",
        "factory answer acme-web 12 --text - --by jules --json",
        "factory answer acme-web 12 update --text - --by jules",
        "factory answer acme-web 0 --text - --by jules",
        "factory answer acme-web 12 retry --by -jules",
        "factory answer acme-web 12 retry --by jan;it",
        "factory answer acme-web 12 retry --by",
        "factory answer acme-web 12 retry --by jules --json",
        "factory answer acme-web 12 retry",
        "factory answer acme-web 12 retry --by  jules",
        "factory answer acme-web retry --by jules",
    ] {
        assert!(parse(command, &c).is_err(), "{command:?} was taken");
    }
}

#[test]
fn gate_refuses_an_issue_that_is_not_a_number() {
    for n in [
        "0",
        "07",
        "1000000000",
        "-1",
        "1e3",
        "+4",
        "４",
        "",
        "3 4",
        "398;",
    ] {
        let command = format!("factory history acme-web --issue {n}");
        assert!(parse(&command, &chat()).is_err(), "{command:?} was taken");
    }
}

/// A request for each arm of the gate's `parse`, and the form `industry
/// millwright-gate`'s help gives it. Two arms can share a form, as `disk` and
/// `disk --full` do. The arms' patterns are read from `gate.rs` by [`arms`].
const C_FULL: &str = "0123456789abcdef0123456789abcdef01234567";

/// The gate's one write word for the plugin page: a person's code approval
/// for a commit goes to the factory as `factory plugin-approve <project>
/// <name> <commit>` (spec `2026-12-07-plugin-page.md`, "What each factory
/// runs"): the words name only the factory, the plugin and the commit, and
/// the `dist/` hash and the account id of the code record come from the
/// record, never from the request.
#[test]
fn gate_allows_the_plugin_approve_of_a_factory_of_workshop_only() {
    let c = chat();
    assert_eq!(
        parse(
            &format!("factory plugin-approve acme-web review {C_FULL}"),
            &c
        ),
        Ok(Gated::PluginApprove {
            name: "acme-web".to_owned(),
            plugin: "review".to_owned(),
            commit: C_FULL.to_owned(),
        })
    );
    for bad in [
        format!("factory plugin-approve other review {C_FULL}"),
        format!("factory plugin-approve acme-web Review {C_FULL}"),
        format!("factory plugin-approve acme-web pluginname123 {C_FULL}"),
        format!("factory plugin-approve acme-web 9review {C_FULL}"),
        "factory plugin-approve acme-web review 0123456789abcdef0123456789abcdef012345".to_owned(),
        "factory plugin-approve acme-web review 0123456789ABCDEF0123456789abcdef01234567"
            .to_owned(),
        "factory plugin-approve acme-web review v1.0.0".to_owned(),
        "factory plugin-approve acme-web review".to_owned(),
        "factory plugin-approve acme-web".to_owned(),
        format!("factory plugin-approve acme-web review {C_FULL} extra"),
        format!("factory plugin-approve acme-web review {C_FULL} --by 42"),
        format!("factory plugin-approve acme-web --chat obeya review {C_FULL}"),
    ] {
        assert!(parse(&bad, &c).is_err(), "{bad:?} was taken");
    }
}

/// The approval word is gated by the factory's `plugin-fleet` word: a
/// factory listing exactly the vendored kit's words is managed and is
/// refused for lacking it, one that lists it is refused only because the
/// factory's approval command is still being built (#1760).
#[test]
fn the_plugin_approval_needs_the_plugin_fleet_word() {
    let mut words = factory_api::kit_words();
    let api = |words: &[&str]| {
        factory_api::Api::parse(
            &serde_json::json!({"api": 1, "repo": "acme/acme-web", "features": words}).to_string(),
        )
        .unwrap()
    };
    let kit = api(&words);
    kit.check_manageable().unwrap();
    assert_eq!(
        industry::gate::plugin_approve_refused(&kit),
        "the factory lacks plugin-fleet, so it takes no plugin approval"
    );
    words.extend(factory_api::PLUGIN_WORDS);
    assert_eq!(
        industry::gate::plugin_approve_refused(&api(&words)),
        "the factory's plugin approval command is still being built (tehas-factory#3301)"
    );
}

const FORMS: [(&str, &str); 22] = [
    ("status --json", "status --json"),
    ("usage --json acme-web", "usage --json <project>"),
    ("live --json", "live --json"),
    ("factory drain acme-web", "drain"),
    ("factory undrain acme-web", "undrain"),
    ("factory hold acme-web", "hold"),
    ("factory api acme-web", "api"),
    ("factory disk acme-web", "disk [--full]"),
    ("factory disk acme-web --full", "disk [--full]"),
    ("factory clean acme-web", "clean [--dry-run]"),
    ("factory clean acme-web --dry-run", "clean [--dry-run]"),
    ("factory history acme-web", "history"),
    ("factory status acme-web", "status"),
    ("factory history acme-web --issue 12", "history --issue <n>"),
    ("factory order acme-web", "order"),
    ("factory order acme-web clear", "order clear"),
    (
        "factory order acme-web --issues 1,2 --only",
        "order --issues <list> --only",
    ),
    (
        "factory plugin-skills acme-web --chat obeya",
        "plugin-skills --chat <obeya|wizard|assistant>",
    ),
    (
        "factory plugin-approve acme-web review 0123456789abcdef0123456789abcdef01234567",
        "plugin-approve <name> <commit>",
    ),
    (
        "factory answer acme-web 12 retry --by jules",
        "answer <n> <choice> --by <login>",
    ),
    ("factory question acme-web 12", "question <n>"),
    (
        "factory answer acme-web 12 --text - --by jules",
        "answer <n> --text - --by <login>",
    ),
];

/// The patterns of the arms of `parse`'s match, but its last, from its source:
/// each from its `[` to the `] =>` after it, with its whitespace made even,
/// and each `_ if command == gate_client::<NAME> =>` as the words of that
/// request line, quoted. An arm this does not know how to read fails the
/// test, and so does a count of arms other than the source's. [`fits`] cannot
/// read an arm that joins patterns with `|` or has another `if`, which fails
/// the test too.
fn arms() -> Vec<String> {
    let source = include_str!("../../src/gate.rs");
    let body = source.split_once("pub fn parse(").unwrap().1;
    let body = body.split_once("match words.as_slice() {\n").unwrap().1;
    let body = body.split_once("\n        _ =>").unwrap().0;
    // rustfmt, which the gate checks, puts each arm 8 spaces in.
    let mut arms = Vec::new();
    let mut lines = 0;
    for line in body.lines() {
        let Some(rest) = line.strip_prefix("        ") else {
            continue;
        };
        if let Some(name) = rest
            .strip_prefix("_ if command == gate_client::")
            .and_then(|r| r.split_once(" =>"))
            .map(|(name, _)| name)
        {
            let request = match name {
                "STATUS" => gate_client::STATUS,
                "LIVE" => gate_client::LIVE,
                other => panic!("a request line of gate-client this test does not know: {other}"),
            };
            let words: Vec<String> = request.split(' ').map(|w| format!("{w:?}")).collect();
            arms.push(words.join(", "));
            lines += 1;
        } else if !rest.starts_with([' ', '[', ']', '}']) {
            panic!("an arm of parse this test cannot read: {line}");
        }
    }
    let mut rest = format!("\n{body}");
    while let Some((_, after)) = rest.split_once("\n        [") {
        let (arm, next) = after.split_once("] =>").expect("an arm ends in `] =>`");
        let even = arm.split_whitespace().collect::<Vec<_>>().join(" ");
        arms.push(even.trim_end_matches(',').to_owned());
        rest = format!("\n{next}");
    }
    assert!(!arms.is_empty(), "no arm of parse was read");
    assert_eq!(
        arms.len(),
        body.matches("] =>").count() + lines,
        "an arm of parse was not read"
    );
    arms
}

/// Whether `request` fits `arm`, a pattern as [`arms`] gives it: as many
/// words, each quoted word the same, and any word for a name. A part that is
/// neither a quoted word nor a name fails the test.
fn fits(arm: &str, request: &str) -> bool {
    let parts: Vec<Option<&str>> = arm
        .split(", ")
        .map(|part| {
            let quoted = part.strip_prefix('"').and_then(|p| p.strip_suffix('"'));
            let name = part.starts_with(|c: char| c.is_ascii_lowercase())
                && part.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
            assert!(
                quoted.is_some_and(|q| !q.contains('"')) || name,
                "a part of an arm this test cannot read: {part} in {arm}"
            );
            quoted
        })
        .collect();
    let words: Vec<&str> = request.split(' ').collect();
    parts.len() == words.len()
        && parts
            .iter()
            .zip(&words)
            .all(|(part, word)| part.is_none_or(|p| p == *word))
}

/// The gate's part of the program's help, from its list of forms on. The bare
/// binary prints the help to its standard error and exits 64. Whitespace is
/// made even, so text over two lines reads as one.
fn gate_help() -> String {
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .env("PATH", "")
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(64),
        "the bare binary owes the usage"
    );
    let usage = String::from_utf8_lossy(&out.stderr);
    let flat = usage.split_whitespace().collect::<Vec<_>>().join(" ");
    let (_, help) = flat
        .split_once("SSH_ORIGINAL_COMMAND when it is exactly ")
        .expect("the gate's list of forms");
    let (help, _) = help
        .split_once(" disk guard read the disk ")
        .expect("the part after the gate's");
    help.to_owned()
}

/// Whether the gate takes `choice` as an answer's `<choice>`.
fn takes(choice: &str) -> bool {
    let command = format!("factory answer acme-web 12 {choice} --by jules");
    parse(&command, &chat()).is_ok()
}

/// Every [`Choice`], one after the other, `None` first and last. A variant
/// that is not here does not build.
fn next_choice(after: Option<Choice>) -> Option<Choice> {
    Some(match after {
        None => Choice::Retry,
        Some(Choice::Retry) => Choice::RetryText,
        Some(Choice::RetryText) => Choice::Park,
        Some(Choice::Park) => Choice::Option(1),
        Some(Choice::Option(_)) => Choice::Update,
        Some(Choice::Update) => Choice::End,
        Some(Choice::End) => Choice::Text("words".to_owned()),
        Some(Choice::Text(_)) => return None,
    })
}

/// The help gives each word the gate takes as an answer's `<choice>`, and no
/// other. It is held to [`Choice`], which owns the words, three ways: the word
/// of each variant, the words `Choice::from_word` is written with, and what
/// the gate takes. `<k>` is held at both its limits.
#[test]
fn the_help_gives_the_words_an_answer_takes() {
    let help = gate_help();
    let (_, text) = help.split_once("<choice> is ").expect("the choice words");
    let (words, limits) = text.split_once(", with <k> from ").expect("<k>'s limits");
    let words = words.replace(" or ", ", ");
    let mut given: Vec<&str> = words.split(", ").collect();
    given.sort_unstable();

    let mut owned = Vec::new();
    let mut at = next_choice(None);
    while let Some(choice) = at {
        // Text has no word: it is the `--text -` form.
        if let Some(word) = choice.word() {
            owned.push(match choice {
                Choice::Option(k) => word.replace(&k.to_string(), "<k>"),
                _ => word,
            });
        }
        at = next_choice(Some(choice));
    }
    owned.sort();
    assert_eq!(given, owned, "the help's words and Choice's differ");

    // A word from_word takes beside those of Choice::word, as an alias would be.
    let source = include_str!("../../../factory-api/src/factory.rs");
    let (_, body) = source
        .split_once("pub fn from_word(word: &str) -> Option<Choice> {")
        .unwrap();
    let (body, _) = body.split_once("\n    }\n").unwrap();
    let mut read: Vec<&str> = body.split('"').skip(1).step_by(2).collect();
    read.sort_unstable();
    let plain: Vec<&str> = given.iter().map(|w| w.trim_end_matches("<k>")).collect();
    assert_eq!(read, plain, "the help's words and from_word's differ");

    for word in given.iter().filter(|w| !w.contains("<k>")) {
        assert!(takes(word), "the gate refuses {word:?}");
    }
    let (limits, _) = limits.split_once('.').unwrap();
    let range = limits
        .strip_suffix(" and no leading zero")
        .expect("the zero rule");
    let (low, high) = range.split_once(" to ").unwrap();
    let (low, high): (u32, u32) = (low.parse().unwrap(), high.parse().unwrap());
    for k in low..=high {
        assert!(takes(&format!("option:{k}")), "the gate refuses {k}");
        assert!(!takes(&format!("option:0{k}")), "the gate takes 0{k}");
    }
    assert!(
        !takes(&format!("option:{}", low - 1)),
        "below the low limit"
    );
    assert!(
        !takes(&format!("option:{}", high + 1)),
        "past the high limit"
    );
}

/// Every [`ChatHost`], as [`next_choice`] gives every [`Choice`].
fn next_chat(after: Option<ChatHost>) -> Option<ChatHost> {
    Some(match after {
        None => ChatHost::Obeya,
        Some(ChatHost::Obeya) => ChatHost::Wizard,
        Some(ChatHost::Wizard) => ChatHost::Assistant,
        Some(ChatHost::Assistant) => return None,
    })
}

/// The same for `--chat`: the help gives each [`ChatHost`]'s word, and the
/// gate takes each word it gives. Unlike the choice test, this does not read
/// `ChatHost::from_word`, so it does not catch a second word for a chat.
#[test]
fn the_help_gives_the_chats_plugin_skills_takes() {
    let help = gate_help();
    let (_, text) = help.split_once("--chat <").unwrap();
    let (words, _) = text.split_once('>').unwrap();
    let given: Vec<&str> = words.split('|').collect();
    let owned: Vec<&str> = std::iter::successors(next_chat(None), |h| next_chat(Some(*h)))
        .map(ChatHost::word)
        .collect();
    assert_eq!(given, owned, "the help's chats and ChatHost's differ");
    for word in given {
        let command = format!("factory plugin-skills acme-web --chat {word}");
        assert!(parse(&command, &chat()).is_ok(), "the gate refuses {word}");
    }
}

/// The gate takes the forms its help gives, and its help gives no other. A
/// form that works but is not in the help reads as one the gate refuses. Both
/// sides are compared whole with [`FORMS`]. Each of its requests fits one of
/// `parse`'s arms, and each arm one request. Its forms are the list in the
/// gate's part of the help. The words an answer's
/// `<choice>` and `--chat` take have tests of their own. This does not check
/// code around that match.
#[test]
fn the_gate_takes_the_forms_its_help_gives() {
    let c = chat();
    let arms = arms();
    let mut requests = vec![0; arms.len()];
    for (command, _) in FORMS {
        assert!(
            parse(command, &c).is_ok(),
            "the parser no longer takes {command:?}"
        );
        let of: Vec<usize> = (0..arms.len())
            .filter(|&n| fits(&arms[n], command))
            .collect();
        assert_eq!(of.len(), 1, "{command:?} fits arms {of:?} of {arms:#?}");
        requests[of[0]] += 1;
    }
    for (arm, n) in arms.iter().zip(requests) {
        assert_eq!(n, 1, "requests in FORMS for the arm {arm}");
    }

    let help = gate_help();
    let (list, _) = help
        .split_once(", each of a <project>")
        .expect("the end of the gate's list of forms");
    let (own, of_factory) = list
        .split_once(", or factory ")
        .expect("the forms that start with `factory`");
    let of_factory = of_factory.replace(" or ", ", ");
    let mut given: Vec<String> = own.split(", ").map(str::to_owned).collect();
    given.extend(of_factory.split(", ").map(|form| format!("factory {form}")));
    given.sort_unstable();
    let mut forms: Vec<String> = FORMS
        .iter()
        .map(|(request, form)| match request.starts_with("factory ") {
            true => format!("factory {form}"),
            false => (*form).to_owned(),
        })
        .collect();
    forms.sort_unstable();
    forms.dedup();
    assert_eq!(given, forms, "the gate's help and FORMS differ");
}

#[test]
fn gate_refuses_other_factory() {
    for command in [
        "factory drain other",
        "factory api other",
        "factory disk other",
        "factory disk other --full",
        "factory clean other",
        "factory clean other --dry-run",
        "factory status other",
        "factory history other --issue 4",
    ] {
        let e = parse(command, &chat()).unwrap_err();
        assert!(e.contains("other"), "{e}");
    }
}

#[test]
fn gate_refuses_other_commands() {
    for command in [
        "factory stop acme-web",
        "factory upgrade acme-web",
        "factory destroy acme-web --delete-disk",
        "factory drain acme-web --repo /tmp",
        "factory drain",
        "factory api",
        "factory api acme-web --json",
        "factory disk",
        "factory clean",
        "factory history",
        "factory history acme-web --json",
        "factory history acme-web --after 1-1-1",
        "factory status",
        "factory status acme-web --json",
        "factory status  acme-web",
        "factory history acme-web --issue",
        "factory history acme-web --issue 4 --json",
        "factory history acme-web --issue=4",
        "factory history --issue 4 acme-web",
        "factory history acme-web /tmp",
        "factory  history acme-web",
        "factory history  acme-web",
        " history acme-web",
        "factory history acme-web\n",
        "factory history\tacme-web",
        "factory history acme-web; rm -rf /",
        "history --json",
        "factory disk acme-web --dry-run",
        "factory clean acme-web --full",
        "factory clean acme-web --dry-run --force",
        "factory clean acme-web /home",
        "status",
        "status --json; rm -rf /",
        "status  --json",
        " status --json",
        "status --json\n",
        "status\t--json",
        "usage",
        "usage --json --state /tmp",
        "usage --records /tmp/x --json",
        "usage  --json",
        " usage --json",
        "usage --json\n",
        "usage\t--json",
        "usage --json; rm -rf /",
        "usage --json acme-web --state /tmp",
        "usage --json acme-web; rm -rf /",
        "usage --json  acme-web",
        "usage --json acme-web ",
        "usage --json acme-web --json",
        "factory  drain acme-web",
        "loop --repo x --state y",
        "",
    ] {
        assert!(parse(command, &chat()).is_err(), "{command:?} was allowed");
    }
}

#[test]
fn the_disk_and_the_cleaner_run_as_the_factorys_user() {
    let i = Incus {
        user: "tehas".to_owned(),
        project: None,
    };
    let prefix = [
        "exec",
        "acme-web",
        "--cwd",
        "/home/tehas",
        "--",
        "/usr/sbin/runuser",
        "-u",
        "tehas",
        "--",
    ];
    let clean = i.clean_args("acme-web", true);
    assert_eq!(clean[..9], prefix);
    assert_eq!(
        clean[9..],
        [
            "env",
            "HOME=/home/tehas",
            "/home/tehas/tehas/bin/tehasbot",
            "clean",
            "--dry-run"
        ]
    );
    assert_eq!(i.clean_args("acme-web", false).last().unwrap(), "clean");
    let disk = i.disk_args("acme-web", false);
    assert_eq!(disk[..9], prefix);
    assert_eq!(disk[9..], ["/home/tehas/tehas/bin/tehas", "disk", "--json"]);
    assert_eq!(
        i.disk_args("acme-web", true)[9..],
        ["/home/tehas/tehas/bin/tehas", "disk", "--full", "--json"]
    );
}

// --- The command ---------------------------------------------------------------

fn dir() -> TestDir {
    TestDir::new("industry-gate")
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn append(path: &Path, text: &str) {
    let old = std::fs::read_to_string(path).unwrap();
    std::fs::write(path, format!("{old}{text}")).unwrap();
}

/// The example's pool, which ships with no servers, with one: `[workshop]` needs it.
fn with_a_server(toml: &Path) {
    let text = std::fs::read_to_string(toml).unwrap();
    assert!(text.contains("\nservers = []\n"));
    let text = text.replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    std::fs::write(toml, text).unwrap();
}

/// The example settings, in `d/repo`, with `[workshop]` for acme-web when
/// `with_chat`.
fn settings_repo(d: &TestDir, with_chat: bool) -> PathBuf {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let repo = d.path().join("repo");
    copy_tree(&example, &repo);
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
    if with_chat {
        with_a_server(&repo.join("industry.toml"));
        append(
            &repo.join("industry.toml"),
            "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
             model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
        );
        let factory = repo.join("factories/acme-web");
        append(&factory.join("instance.env"), "");
        std::fs::write(
            factory.join("millwright.env"),
            "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n",
        )
        .unwrap();
    }
    repo
}

/// Run the gate with `command` as `SSH_ORIGINAL_COMMAND`: its exit code, its
/// output and its error.
fn gate(command: Option<&str>, args: &[&Path]) -> (i32, String, String) {
    gate_journal(command, args).0
}

/// A `logger` and an `incus` of the test's, first on the PATH: `logger`
/// writes its arguments to `journal` rather than to the host's journal, and
/// `incus` refuses everything, so a drain stops before any machine.
fn fake_bin(d: &TestDir) -> (PathBuf, PathBuf) {
    fake_bin_with(
        d,
        "#!/bin/sh\necho 'Error: not allowed in this test' >&2\nexit 1\n",
    )
}

/// [`fake_bin`] with `machine` as the script of the machine's command.
pub(super) fn fake_bin_with(d: &TestDir, machine: &str) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt as _;
    let bin = d.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let journal = d.path().join("journal");
    let scripts = [
        (
            "logger",
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
                journal.display()
            ),
        ),
        ("incus", machine.to_owned()),
    ];
    for (name, text) in scripts {
        let path = bin.join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    (bin, journal)
}

/// The PATH with `bin` first. Every test that runs the gate puts the
/// test's `logger` there, so no test writes to the journal of the machine
/// it runs on.
pub(super) fn on_path(bin: &Path) -> String {
    let path = std::env::var("PATH").unwrap_or_default();
    format!("{}:{path}", bin.display())
}

/// `gate`, and what it wrote to the journal, one line per `logger` call.
fn gate_journal(command: Option<&str>, args: &[&Path]) -> ((i32, String, String), String) {
    let d = dir();
    let (bin, journal) = fake_bin(&d);
    let mut cmd = process::Command::new(env!("CARGO_BIN_EXE_industry"));
    cmd.arg("millwright-gate")
        .args(args)
        .env_remove("SSH_ORIGINAL_COMMAND")
        .env("PATH", on_path(&bin))
        .env("GATE_TEST_SECRET", "s3cr3t-value");
    if let Some(c) = command {
        cmd.env("SSH_ORIGINAL_COMMAND", c);
    }
    let out = cmd.output().expect("the command runs");
    let written = std::fs::read_to_string(&journal).unwrap_or_default();
    (
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ),
        written,
    )
}

/// The gate's journal lines: each with its tag and a UTC time, then the
/// request and its outcome, which is what is returned.
fn journal_lines(written: &str) -> Vec<&str> {
    written
        .lines()
        .map(|l| {
            let rest = l
                .strip_prefix("-t industry-millwright-gate -- ")
                .unwrap_or_else(|| panic!("tagged, the line after --: {written}"));
            let (at, text) = rest.split_once(' ').unwrap();
            DateTime::parse_from_rfc3339(at).unwrap_or_else(|e| panic!("{at}: {e}"));
            assert!(at.ends_with('Z'), "UTC: {at}");
            text
        })
        .collect()
}

/// The one journal line of a request that does not wait.
fn journal_line(written: &str) -> &str {
    let lines = journal_lines(written);
    assert_eq!(lines.len(), 1, "one line per request: {written}");
    lines[0]
}

#[test]
fn a_drain_through_the_gate_leaves_its_line_in_the_journal() {
    let d = dir();
    let repo = settings_repo(&d, true);
    for verb in ["drain", "undrain"] {
        let asked = format!("factory {verb} acme-web");
        let ((code, _, err), written) = gate_journal(Some(&asked), &[Path::new("--repo"), &repo]);
        assert_eq!(code, 1, "the test's incus refuses: {err}");
        let lines = journal_lines(&written);
        assert_eq!(lines.len(), 2, "started, then the outcome: {written}");
        // On the host before the drain waits for anything.
        assert_eq!(lines[0], format!("{asked:?}: started"));
        let text = lines[1];
        assert!(text.starts_with(&format!("{asked:?}: failed: ")), "{text}");
        assert!(text.contains("not allowed in this test"), "{text}");
        assert_eq!(
            err.lines().last().unwrap(),
            format!("industry millwright-gate: {text}"),
            "the same line on stderr"
        );
    }
}

/// The work asked for through the gate goes on when who asked has gone and
/// nothing it prints can be written.
#[test]
fn the_gates_work_outlives_who_asked_for_it() {
    let d = dir();
    let repo = settings_repo(&d, true);
    let machine = "#!/bin/sh\ncase \"$*\" in *'limit --json') echo '{\"api\":1,\"state\":\"none\"}' ;; esac\n";
    let (bin, journal) = fake_bin_with(&d, machine);
    let (gone, to) = std::io::pipe().unwrap();
    drop(gone);
    let asked = "factory undrain acme-web";
    let ended = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["millwright-gate", "--repo"])
        .arg(&repo)
        .env("SSH_ORIGINAL_COMMAND", asked)
        .env("PATH", on_path(&bin))
        .stdout(to.try_clone().unwrap())
        .stderr(to)
        .status()
        .unwrap();
    assert_eq!(ended.code(), Some(0));
    let written = std::fs::read_to_string(&journal).unwrap();
    let lines = journal_lines(&written);
    assert_eq!(lines.len(), 2, "{written}");
    assert!(!lines[1].contains("failed"), "{written}");
}

#[test]
fn a_refused_request_leaves_its_line_in_the_journal() {
    let d = dir();
    let repo = settings_repo(&d, true);
    let (_, written) = gate_journal(Some("factory stop acme-web"), &[Path::new("--repo"), &repo]);
    let text = journal_line(&written);
    assert!(text.contains("factory stop acme-web"), "{text}");
    assert!(text.contains("refused"), "{text}");
    assert!(!written.contains("s3cr3t-value"), "never the environment");
}

#[test]
fn a_gate_whose_journal_fails_still_answers() {
    let d = dir();
    let repo = settings_repo(&d, true);
    let state = d.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("status.json"), r#"{"at":1763000000,"pools":[]}"#).unwrap();
    let bin = d.path().join("failing");
    std::fs::create_dir_all(&bin).unwrap();
    let logger = bin.join("logger");
    std::fs::write(&logger, "#!/bin/sh\necho 'no journal here' >&2\nexit 1\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&logger, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .arg("millwright-gate")
        .arg("--repo")
        .arg(&repo)
        .arg("--state")
        .arg(&state)
        .env("PATH", on_path(&bin))
        .env("SSH_ORIGINAL_COMMAND", "status --json")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{err}");
    assert!(err.contains("the journal"), "says why: {err}");
    assert!(err.contains("no journal here"), "{err}");
}

#[test]
fn gate_exits_77_on_refusal() {
    let d = dir();
    let repo = settings_repo(&d, true);
    for command in [Some("factory stop acme-web"), Some(""), None] {
        let (code, out, err) = gate(command, &[Path::new("--repo"), &repo]);
        assert_eq!(code, 77, "{command:?}: {err}");
        assert!(out.is_empty(), "{out}");
        assert_eq!(err.lines().count(), 1, "one line per request: {err}");
        assert!(err.contains("refused"), "{err}");
        assert!(
            !err.contains("s3cr3t-value"),
            "never the environment: {err}"
        );
    }
    let (_, _, err) = gate(Some("factory stop acme-web"), &[Path::new("--repo"), &repo]);
    assert!(
        err.contains("factory stop acme-web"),
        "names the command: {err}"
    );
}

#[test]
fn gate_exits_78_without_chat() {
    let d = dir();
    let repo = settings_repo(&d, false);
    let (code, out, err) = gate(Some("status --json"), &[Path::new("--repo"), &repo]);
    assert_eq!(code, 78, "{err}");
    assert!(out.is_empty(), "{out}");
    assert!(err.contains("[workshop]"), "{err}");
}

#[test]
fn gate_exits_78_on_malformed_settings() {
    let d = dir();
    let repo = settings_repo(&d, true);
    std::fs::remove_file(repo.join("factories/acme-web/millwright.env")).unwrap();
    let (code, _, err) = gate(Some("status --json"), &[Path::new("--repo"), &repo]);
    assert_eq!(code, 78, "{err}");
    assert!(err.contains("millwright.env"), "{err}");
}

/// `settings_repo` with chat, and acme-api beside acme-web in `[workshop]`,
/// holding a file no factory has (#1308).
fn one_factory_refused(d: &TestDir) -> PathBuf {
    let repo = settings_repo(d, true);
    copy_tree(
        &repo.join("factories/acme-web"),
        &repo.join("factories/acme-api"),
    );
    let toml = repo.join("industry.toml");
    let was = std::fs::read_to_string(&toml).unwrap();
    let text = was.replace(
        "factories = [\"acme-web\"]\nmodel",
        "factories = [\"acme-web\", \"acme-api\"]\nmodel",
    );
    assert_ne!(text, was, "[workshop] names acme-web");
    std::fs::write(&toml, text).unwrap();
    std::fs::write(repo.join("factories/acme-api/sandbox.txt"), "\n").unwrap();
    repo
}

#[test]
fn gate_refuses_only_the_requests_that_name_a_refused_factory() {
    let d = dir();
    let repo = one_factory_refused(&d);
    let state = d.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("status.json"), r#"{"at":1763000000,"pools":[]}"#).unwrap();
    let args = [Path::new("--repo"), &repo, Path::new("--state"), &state];

    let (code, out, err) = gate(Some("status --json"), &args);
    assert_eq!(code, 0, "the status needs no factory's files: {err}");
    assert!(out.contains("1763000000"), "{out}");

    let (code, out, err) = gate(Some("factory drain acme-api"), &args);
    assert_eq!(code, 78, "{err}");
    assert!(out.is_empty(), "{out}");
    assert!(
        err.contains("factories/acme-api is refused")
            && err.contains("factories/acme-api/sandbox.txt: not a file a factory has"),
        "names the factory and the file: {err}"
    );
    assert!(!err.contains("not in factories/"), "{err}");

    // acme-web's request goes on to the machine, which this test's incus
    // refuses: a failure of the request, not of the settings.
    let (code, _, err) = gate(Some("factory api acme-web"), &args);
    assert_ne!(code, 78, "{err}");
    assert!(!err.contains("refused"), "{err}");
}

#[test]
fn gate_status_prints_the_view() {
    let d = dir();
    let repo = settings_repo(&d, true);
    let state = d.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("status.json"), r#"{"at":1763000000,"pools":[]}"#).unwrap();
    let (code, out, err) = gate(
        Some("status --json"),
        &[Path::new("--repo"), &repo, Path::new("--state"), &state],
    );
    assert_eq!(code, 0, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).expect(&out);
    assert_eq!(
        v["api"],
        industry_loop::status::API,
        "the view, not the loop's file"
    );
    assert_eq!(v["at"], 1763000000);
    assert_eq!(err.lines().count(), 1, "one line per request: {err}");
    assert!(err.contains("status --json"), "{err}");
}

/// The gate's `status --json` prints the adapter row of a factory's row as
/// the loop left it (#2506): the view the chat sees names the adapter the
/// factory reported, with its state.
#[test]
fn gate_status_json_carries_the_adapter_row() {
    let d = dir();
    let repo = settings_repo(&d, true);
    let state = d.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("status.json"),
        r#"{"at":1763000000,"pools":[{"name":"main","ceiling":4,"max_wait":86400,
            "factories":[{"name":"acme-web","priority":"high","tag":"v0.9.0",
                          "installed":null,"running":0,"cycles":null,"plan":null,
                          "why":null,"held":0,"problem":null,"limit_at":null,
                          "adapter":{"read":"row","tag":"v0.9.0",
                                     "commit":"0123456789abcdef0123456789abcdef01234567",
                                     "asset_sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                                     "component_sha256":"fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
                                     "state":"ready","why":null}}]}]}"#,
    )
    .unwrap();
    let (code, out, err) = gate(
        Some("status --json"),
        &[Path::new("--repo"), &repo, Path::new("--state"), &state],
    );
    assert_eq!(code, 0, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).expect(&out);
    let adapter = &v["pools"][0]["factories"][0]["adapter"];
    assert_eq!(adapter["read"], "row");
    assert_eq!(adapter["tag"], "v0.9.0");
    assert_eq!(adapter["state"], "ready");
    assert_eq!(adapter["why"], serde_json::Value::Null);
}

#[test]
fn gate_status_without_state_exits_78() {
    let d = dir();
    let repo = settings_repo(&d, true);
    let (code, out, err) = gate(Some("status --json"), &[Path::new("--repo"), &repo]);
    assert_eq!(code, 78, "{err}");
    assert!(out.is_empty(), "{out}");
    assert!(err.contains("--state"), "{err}");
}

#[test]
fn gate_needs_repo() {
    let (code, _, _) = gate(Some("status --json"), &[]);
    assert_eq!(code, 64);
}

// --- usage --json ---------------------------------------------------------------

/// The settings, and the state directory of a host: `state/loop`, which the
/// gate's `--state` names, beside `state/gateway`.
struct Host {
    d: TestDir,
    repo: PathBuf,
    state: PathBuf,
}

impl Host {
    fn gateway(&self) -> PathBuf {
        self.state.parent().unwrap().join("gateway")
    }

    fn usage(&self) -> (i32, String, String) {
        gate(
            Some("usage --json acme-web"),
            &[
                Path::new("--repo"),
                &self.repo,
                Path::new("--state"),
                &self.state,
            ],
        )
    }
}

fn host() -> Host {
    let d = dir();
    let repo = settings_repo(&d, true);
    let state = d.path().join("state/loop");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(d.path().join("state/gateway")).unwrap();
    Host { d, repo, state }
}

fn answer_of(out: &str) -> serde_json::Value {
    serde_json::from_str(out).expect(out)
}

fn record_line(when: DateTime<Utc>, input: u64) -> String {
    let line = serde_json::to_string(&Record {
        time: when,
        caller: "acme-web".to_owned(),
        project: None,
        issue: None,
        pool: "main".to_owned(),
        model: Some("m".to_owned()),
        status: 200,
        stream: false,
        tokens: Tokens::Counted(Usage {
            input,
            output: 1,
            cached: None,
        }),
        ended: None,
    })
    .unwrap();
    format!("{line}\n")
}

/// Exit 78, nothing printed, one line on stderr saying why.
fn assert_stopped((code, out, err): (i32, String, String), says: &str) {
    assert_eq!(code, 78, "{err}");
    assert!(out.is_empty(), "nothing printed: {out}");
    assert_eq!(err.lines().count(), 1, "one line per request: {err}");
    assert!(err.contains(says), "{says:?} in {err}");
}

#[test]
fn gate_usage_finds_the_records_of_a_host_from_the_loops_state() {
    let l = Layout::system();
    let units = units(&l, &l.settings(), None);
    let (_, unit) = units
        .iter()
        .find(|(name, _)| name == "industry-gateway.service")
        .unwrap();
    let records = industry_loop::usage::records_path(None, Some(&l.state("loop")))
        .expect("beside the loop's");
    assert!(
        unit.contains(&format!("--records {}\n", records.display())),
        "the path the gateway's unit names: {} in {unit}",
        records.display()
    );
}

#[test]
fn gate_usage_prints_the_totals() {
    let h = host();
    let now = Utc::now();
    let records = h.gateway().join("records.jsonl");
    std::fs::write(&records, record_line(now, 10)).unwrap();
    let (code, out, err) = h.usage();
    assert_eq!(code, 0, "{err}");
    let v = answer_of(&out);
    assert_eq!(v["behind_bytes"], 0);
    assert_eq!(v["last_5m"][0]["factory"], "acme-web");
    assert_eq!(v["last_5m"][0]["input"], 10);
    assert_eq!(v["days"][0]["requests"], 1);
    assert!(v["in_flight"].is_null(), "{v}");
    assert!(h.gateway().join("usage.db").is_file());
    assert_eq!(err.lines().count(), 1, "one line per request: {err}");
    assert!(err.contains("usage --json"), "{err}");
}

#[test]
fn gate_usage_takes_the_records_from_the_setting() {
    let h = host();
    let elsewhere = h.d.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let records = elsewhere.join("records.jsonl");
    std::fs::write(&records, record_line(Utc::now(), 7)).unwrap();
    set_records(&h, &records);
    let (code, out, err) = gate(
        Some("usage --json acme-web"),
        &[Path::new("--repo"), &h.repo],
    );
    assert_eq!(code, 0, "needs no --state: {err}");
    assert_eq!(answer_of(&out)["last_5m"][0]["input"], 7);
    assert!(elsewhere.join("usage.db").is_file());
}

/// `[gateway] records`, as a settings file from before the install has it.
fn set_records(h: &Host, records: &Path) {
    let text = std::fs::read_to_string(h.repo.join("industry.toml")).unwrap();
    let with = text.replace(
        "[gateway]\n",
        &format!("[gateway]\nrecords = {:?}\n", records.display().to_string()),
    );
    std::fs::write(h.repo.join("industry.toml"), with).unwrap();
}

#[test]
fn gate_usage_stops_when_the_setting_is_not_the_file_the_unit_writes() {
    let h = host();
    let old = h.d.path().join("old");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("records.jsonl"), record_line(Utc::now(), 7)).unwrap();
    set_records(&h, &old.join("records.jsonl"));
    let written = h.gateway().join("records.jsonl");
    std::fs::write(written, record_line(Utc::now(), 10)).unwrap();
    assert_stopped(h.usage(), "[gateway] records");
    assert!(!old.join("usage.db").exists(), "nothing made there");
}

#[test]
fn gate_usage_stops_when_the_setting_names_no_file_and_the_unit_writes_one() {
    let h = host();
    let old = h.d.path().join("old");
    std::fs::create_dir_all(&old).unwrap();
    set_records(&h, &old.join("records.jsonl"));
    let written = h.gateway().join("records.jsonl");
    std::fs::write(written, record_line(Utc::now(), 10)).unwrap();
    assert_stopped(h.usage(), "[gateway] records");
}

#[test]
fn gate_usage_takes_a_setting_that_names_the_units_file() {
    let h = host();
    let records = h.gateway().join("records.jsonl");
    std::fs::write(&records, record_line(Utc::now(), 10)).unwrap();
    let link = h.d.path().join("link.jsonl");
    std::os::unix::fs::symlink(&records, &link).unwrap();
    let bare = std::fs::read_to_string(h.repo.join("industry.toml")).unwrap();
    for setting in [records.clone(), link] {
        set_records(&h, &setting);
        let (code, _, err) = h.usage();
        assert_eq!(code, 0, "{}: {err}", setting.display());
        std::fs::write(h.repo.join("industry.toml"), &bare).unwrap();
    }
}

#[test]
fn gate_usage_takes_a_setting_when_the_unit_has_written_nothing() {
    let h = host();
    let elsewhere = h.d.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let records = elsewhere.join("records.jsonl");
    std::fs::write(&records, record_line(Utc::now(), 7)).unwrap();
    set_records(&h, &records);
    let (code, out, err) = h.usage();
    assert_eq!(code, 0, "{err}");
    assert_eq!(answer_of(&out)["last_5m"][0]["input"], 7);
}

#[test]
fn gate_usage_of_a_gateway_that_has_written_nothing_is_the_empty_answer() {
    let h = host();
    let (code, out, err) = h.usage();
    assert_eq!(code, 0, "{err}");
    let v = answer_of(&out);
    assert_eq!(v["hours"], serde_json::json!([]));
    assert_eq!(v["first_error"], serde_json::Value::Null);
}

#[test]
fn gate_usage_without_a_gateway_exits_78() {
    let h = host();
    let text = std::fs::read_to_string(h.repo.join("industry.toml")).unwrap();
    let start = text.find("servers = [").unwrap();
    let end = text.find("[size.small]").unwrap();
    let mut without = format!("{}\n{}", &text[..start], &text[end..]);
    let start = without.find("[gateway]").unwrap();
    let end = without[start..].find("\n\n").unwrap() + start;
    without.replace_range(start..end, "");
    std::fs::write(h.repo.join("industry.toml"), without).unwrap();
    std::fs::copy(
        h.repo.join("models.json"),
        h.repo.join("factories/acme-web/models.json"),
    )
    .unwrap();
    // The settings refuse this before the gate looks: `[workshop]` needs a gateway.
    assert_stopped(h.usage(), "[workshop] needs a [gateway]");
}

#[test]
fn gate_usage_without_state_exits_78() {
    let h = host();
    assert_stopped(
        gate(
            Some("usage --json acme-web"),
            &[Path::new("--repo"), &h.repo],
        ),
        "--state",
    );
}

#[test]
fn gate_usage_with_no_state_directory_for_the_gateway_exits_78() {
    let h = host();
    std::fs::remove_dir(h.gateway()).unwrap();
    assert_stopped(h.usage(), "no state directory");
    assert!(!h.gateway().exists(), "nothing is made in its place");
}

#[test]
fn gate_usage_with_a_database_that_does_not_open_exits_78_and_keeps_it() {
    let h = host();
    let db = h.gateway().join("usage.db");
    std::fs::write(&db, "not a database, and the owner's to decide on").unwrap();
    assert_stopped(h.usage(), "usage.db");
    assert_eq!(
        std::fs::read_to_string(&db).unwrap(),
        "not a database, and the owner's to decide on"
    );
}

#[test]
fn gate_usage_with_a_records_path_that_is_a_directory_exits_78() {
    let h = host();
    std::fs::create_dir(h.gateway().join("records.jsonl")).unwrap();
    assert_stopped(h.usage(), "not a file");
}

#[test]
fn gate_usage_exits_78_without_chat() {
    let d = dir();
    let repo = settings_repo(&d, false);
    assert_stopped(
        gate(Some("usage --json acme-web"), &[Path::new("--repo"), &repo]),
        "[workshop]",
    );
}

#[test]
fn a_broken_usage_leaves_the_status_alone() {
    let h = host();
    std::fs::write(
        h.state.join("status.json"),
        r#"{"at":1763000000,"pools":[]}"#,
    )
    .unwrap();
    std::fs::remove_dir(h.gateway()).unwrap();
    assert_eq!(h.usage().0, 78);
    let (code, out, err) = gate(
        Some("status --json"),
        &[Path::new("--repo"), &h.repo, Path::new("--state"), &h.state],
    );
    assert_eq!(code, 0, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).expect(&out);
    assert_eq!(v["at"], 1763000000);
    assert!(v.get("usage").is_none(), "the contract does not change");
}

#[test]
fn a_gate_killed_at_any_moment_counts_each_record_once() {
    let h = host();
    let now = Utc::now();
    let lines = 30_000;
    let one = record_line(now, 1);
    std::fs::write(h.gateway().join("records.jsonl"), one.repeat(lines)).unwrap();
    let (bin, _) = fake_bin(&h.d);
    let spawn = || {
        process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .env("PATH", on_path(&bin))
            .arg("millwright-gate")
            .arg("--repo")
            .arg(&h.repo)
            .arg("--state")
            .arg(&h.state)
            .env("SSH_ORIGINAL_COMMAND", "usage --json acme-web")
            .stdout(process::Stdio::null())
            .stderr(process::Stdio::null())
            .spawn()
            .unwrap()
    };
    for ms in [1, 5, 10, 20, 40, 80, 160, 320] {
        let mut child = spawn();
        std::thread::sleep(std::time::Duration::from_millis(ms));
        child.kill().unwrap();
        child.wait().unwrap();
    }
    let (code, out, err) = h.usage();
    assert_eq!(code, 0, "{err}");
    let v = answer_of(&out);
    assert_eq!(v["behind_bytes"], 0);
    assert_eq!(v["days"][0]["requests"], lines as u64);
}

// --- factory history ---------------------------------------------------------

/// `industry.toml` with `[archive] dir` pointing at `dir`.
fn with_archive(repo: &Path, dir: &Path) {
    append(
        &repo.join("industry.toml"),
        &format!("\n[archive]\ndir = \"{}\"\n", dir.display()),
    );
}

/// The gate's `factory history`, run against `repo`.
fn history_of(repo: &Path) -> (i32, String, String) {
    gate(
        Some("factory history acme-web"),
        &[Path::new("--repo"), repo],
    )
}

/// Settings with `[workshop]` and an `[archive]` dir that exists, as the gate
/// finds it on a host that set the archive up.
fn archive_repo(d: &TestDir) -> (PathBuf, PathBuf) {
    let repo = settings_repo(d, true);
    let dir = d.path().join("archive");
    std::fs::create_dir_all(&dir).unwrap();
    with_archive(&repo, &dir);
    (repo, dir)
}

#[test]
fn gate_history_without_archive_exits_78_before_the_machine() {
    let d = dir();
    let repo = settings_repo(&d, true);
    assert_stopped(history_of(&repo), "no [archive] in industry.toml");
    assert!(
        !d.path().join("archive").exists(),
        "nothing is made in the archive's place"
    );
}

#[test]
fn gate_history_without_an_archive_directory_exits_78() {
    let d = dir();
    let repo = settings_repo(&d, true);
    with_archive(&repo, &d.path().join("no-such-archive"));
    assert_stopped(history_of(&repo), "no archive directory");
}

#[test]
fn gate_history_of_a_factory_that_does_not_answer_prints_null_lines_and_exits_1() {
    // No incus on this host: the factory's history did not answer, and the
    // panel must be told there is no history rather than shown 0 hours.
    let d = dir();
    let (repo, dir) = archive_repo(&d);
    let (code, out, err) = history_of(&repo);
    assert_eq!(code, 1, "{err}");
    assert_eq!(answer_of(&out)["lines"], serde_json::Value::Null, "{out}");
    assert_eq!(answer_of(&out)["api"], 1, "{out}");
    assert_eq!(err.lines().count(), 1, "one line per request: {err}");
    assert!(err.contains("no history"), "{err}");
    assert!(
        !err.contains("s3cr3t-value"),
        "never the environment: {err}"
    );
    // The cursor is not moved by a read that brought nothing.
    let cursor = dir.join("history/acme-web/lines.cursor");
    assert!(!cursor.exists(), "the cursor stays unread: {cursor:?}");
}

#[test]
fn one_history_of_a_project_holds_its_lock() {
    // A second read of the same project meets 75, the way a second archive
    // run does: the cursor of the lines is moved by one reader alone.
    let d = dir();
    let (repo, dir) = archive_repo(&d);
    let held = provision::history_lock(&dir, "acme-web").unwrap();
    let (code, out, err) = history_of(&repo);
    assert_eq!(code, 75, "{err}");
    assert!(out.is_empty(), "nothing printed: {out}");
    assert!(err.contains("only one may read"), "{err}");
    drop(held);
}

#[test]
fn gate_history_of_a_host_that_cannot_read_its_cursor_exits_78() {
    // The distinction the panel cannot see and a person can: a factory with no
    // history exits 1, while a host whose own files are broken exits 78 with
    // the same `lines: null`, so a status of 1 always means the factory.
    let d = dir();
    let (repo, dir) = archive_repo(&d);
    let history = dir.join("history/acme-web");
    std::fs::create_dir_all(&history).unwrap();
    std::fs::write(history.join("lines.cursor"), "not a cursor\n").unwrap();
    let (code, out, err) = history_of(&repo);
    assert_eq!(code, 78, "{err}");
    assert_eq!(answer_of(&out)["lines"], serde_json::Value::Null, "{out}");
    assert_eq!(err.lines().count(), 1, "one line per request: {err}");
    assert!(err.contains("stopped:"), "{err}");
    assert!(err.contains("is not a cursor"), "{err}");
}

#[test]
fn gate_history_of_a_host_whose_lines_file_is_a_directory_exits_78() {
    let d = dir();
    let (repo, dir) = archive_repo(&d);
    let history = dir.join("history/acme-web");
    std::fs::create_dir_all(&history).unwrap();
    std::fs::write(history.join("lines.cursor"), "1-1-1\n").unwrap();
    std::fs::create_dir_all(history.join("lines.jsonl")).unwrap();
    // Nothing answers the factory's commands on this host, so the read reached
    // no tehas: the host's own file is what stops it, and it is refused before
    // anything is asked, as a broken lines file is no question to take to a
    // factory. The line says which of the two it was.
    let (code, out, err) = history_of(&repo);
    assert_eq!(code, 78, "{err}");
    assert_eq!(answer_of(&out)["lines"], serde_json::Value::Null, "{out}");
    assert!(err.contains("stopped:"), "{err}");
    assert!(err.contains("lines.jsonl"), "{err}");
}

#[test]
fn gate_history_refuses_an_operator_edited_cursor_of_a_fantastic_length() {
    // The cursor file is the operator's to read, so it is read narrowly, as
    // the archive's own cursor is: a line of the whole file never reaches the
    // parse of it.
    let d = dir();
    let (repo, dir) = archive_repo(&d);
    let history = dir.join("history/acme-web");
    std::fs::create_dir_all(&history).unwrap();
    std::fs::write(
        history.join("lines.cursor"),
        format!("{}\n", "1".repeat(2000)),
    )
    .unwrap();
    let (code, _, err) = history_of(&repo);
    assert_eq!(code, 78, "{err}");
    assert!(err.contains("longer than"), "{err}");
}

/// The host side of industry-fleet's unlock is the operator's, run as
/// industry over `sudo`. The gate's list stays as it is and admits none of
/// it.
#[test]
fn gate_refuses_the_fleet_commands() {
    let c = chat();
    for command in [
        "fleet unlock acme-web",
        "fleet unlock --force acme-web",
        "fleet status acme-web",
        "fleet unlock tehas",
        "unlock acme-web",
        "unlock --force acme-web",
        "factory fleet unlock acme-web",
    ] {
        assert!(parse(command, &c).is_err(), "{command}");
    }
}

#[test]
fn gate_allows_the_start_order_of_a_factory() {
    use factory_api::OrderSet;
    use factory_api::factory::OrderAsk;
    let c = chat();
    let read = parse("factory order acme-web", &c).unwrap();
    assert_eq!(read, Gated::Order("acme-web".into()));
    assert_eq!(read.order_ask().unwrap(), OrderAsk::Show);
    let clear = parse("factory order acme-web clear", &c).unwrap();
    assert_eq!(clear, Gated::OrderClear("acme-web".into()));
    assert_eq!(clear.order_ask().unwrap(), OrderAsk::Clear);
    let set = parse("factory order acme-web --issues 12,8 --only", &c).unwrap();
    assert_eq!(
        set,
        Gated::OrderSet {
            name: "acme-web".into(),
            issues: vec![12, 8],
        }
    );
    // The gate adds --only and its reason itself, and no expiry: the order
    // lasts until it is replaced or cleared. factory-api's tests hold the
    // arguments this becomes.
    let ordered = |issues: Vec<u64>| {
        OrderAsk::Set(OrderSet {
            issues,
            only: true,
            for_seconds: None,
            reason: Some("industry queue".to_owned()),
        })
    };
    assert_eq!(set.order_ask().unwrap(), ordered(vec![12, 8]));
    // An empty list: with --only the factory starts nothing.
    let empty = parse("factory order acme-web --issues  --only", &c).unwrap();
    assert_eq!(
        empty,
        Gated::OrderSet {
            name: "acme-web".into(),
            issues: vec![],
        }
    );
    assert_eq!(empty.order_ask().unwrap(), ordered(vec![]));
    assert_eq!(Gated::Api("acme-web".into()).order_ask(), None);
}

#[test]
fn gate_refuses_an_order_it_does_not_build() {
    let c = chat();
    for command in [
        "factory order other",
        "factory order other --issues 1 --only",
        "factory order acme-web --issues 1",
        "factory order acme-web --issues 1 --only --for 600",
        "factory order acme-web --issues 1,1 --only",
        "factory order acme-web --issues 0 --only",
        "factory order acme-web --issues 1;reboot --only",
        "factory order acme-web --issues 1 --only --reason x",
        "factory order acme-web set",
    ] {
        assert!(parse(command, &c).is_err(), "{command}");
    }
}

/// The gate with `command`, and an `incus` of the test's that records its
/// arguments in `ran`, one per line, prints `stdout` and exits `status`.
fn gate_on_incus(command: &str, stdout: &str, status: i32) -> ((i32, String, String), Vec<String>) {
    let (out, ran, _) = gate_on_incus_with(command, stdout, status, b"");
    (out, ran)
}

/// [`gate_on_incus`] with `words` on the gate's standard input, and what
/// the machine's command read on its own.
fn gate_on_incus_with(
    command: &str,
    stdout: &str,
    status: i32,
    words: &[u8],
) -> ((i32, String, String), Vec<String>, Vec<u8>) {
    use std::io::Write as _;
    let d = dir();
    let repo = settings_repo(&d, true);
    let ran = d.path().join("ran");
    let printed = d.path().join("printed");
    std::fs::write(&printed, stdout).unwrap();
    let input = d.path().join("input");
    let machine = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\ncat > '{}'\ncat '{}'\nexit {status}\n",
        ran.display(),
        input.display(),
        printed.display()
    );
    let (bin, _) = fake_bin_with(&d, &machine);
    let mut child = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .arg("millwright-gate")
        .args([Path::new("--repo"), &repo])
        .env("SSH_ORIGINAL_COMMAND", command)
        .env("PATH", on_path(&bin))
        .stdin(process::Stdio::piped())
        .stdout(process::Stdio::piped())
        .stderr(process::Stdio::piped())
        .spawn()
        .expect("the command runs");
    child.stdin.take().unwrap().write_all(words).unwrap();
    let out = child.wait_with_output().unwrap();
    let ran = std::fs::read_to_string(&ran).unwrap_or_default();
    (
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ),
        ran.lines().map(str::to_owned).collect(),
        std::fs::read(&input).unwrap_or_default(),
    )
}

/// A factory's history is longer than its other answers may be.
#[test]
fn a_history_longer_than_another_answer_is_read() {
    let long = format!("{}{}", r#"{"api":1,"runs":[]}"#, " ".repeat(9 << 20));
    let asked = "factory history acme-web --issue 12";
    let ((code, _, err), _) = gate_on_incus(asked, &long, 0);
    assert_eq!(code, 0, "{err}");
    let ((code, _, err), _) = gate_on_incus("factory question acme-web 12", &long, 0);
    assert_ne!(code, 0);
    assert!(err.contains("longer than the 8388608 bytes"), "{err}");
}

/// What a factory's question holds reaches the reader as plain text.
#[test]
fn gate_question_prints_no_control_character() {
    let mut plan: serde_json::Value = serde_json::from_str(factory_api::question_plan()).unwrap();
    fn mark(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Object(o) => {
                for (k, v) in o {
                    match v {
                        serde_json::Value::String(s) if s.contains(' ') || k == "text" => {
                            s.push_str("\u{9b}2J");
                        }
                        v => mark(v),
                    }
                }
            }
            serde_json::Value::Array(a) => a.iter_mut().for_each(mark),
            _ => {}
        }
    }
    mark(&mut plan);
    let asked = "factory question acme-web 12";
    let ((code, out, err), _) = gate_on_incus(asked, &plan.to_string(), 0);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains(" 2J"), "{out}");
    assert!(!out.trim_end().chars().any(char::is_control), "{out:?}");
}

/// The disk guard's lines are its own: a further line of a machine's words is
/// set in under the line it belongs to.
#[test]
fn a_line_of_a_machine_is_no_line_of_the_disk_guards() {
    let d = dir();
    let repo = settings_repo(&d, false);
    let like_ours = "industry disk: pool default: all is well";
    let api = serde_json::json!({
        "api": 1, "tehas": "v2.2.0", "repo": "a/b", "features": factory_api::NEEDED,
    });
    let cycles = serde_json::json!({
        "api": 1, "cycles": {"state": "unreadable", "why": format!("gone\n{like_ours}")},
    });
    let machine = format!(
        "#!/bin/sh\ncase \"$*\" in *'api --json'*) printf '%s\\n' '{api}';; *'disk --cycles'*) printf '%s\\n' '{cycles}';; *) exit 1;; esac\n"
    );
    let (bin, _) = fake_bin_with(&d, &machine);
    let state = d.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["disk", "guard", "--once", "--repo"])
        .arg(&repo)
        .arg("--state")
        .arg(&state)
        .env("PATH", on_path(&bin))
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&out.stdout);
    assert!(out.contains(&format!("\n    {like_ours}")), "{out}");
    assert!(!out.lines().any(|l| l == like_ours), "{out}");
}

/// The question an issue waits on: an issue number of a factory of
/// `[workshop]`, and nothing else.
#[test]
fn gate_allows_a_question_of_a_factory_of_workshop_only() {
    let c = chat();
    assert_eq!(
        parse("factory question acme-web 12", &c),
        Ok(Gated::Question {
            name: "acme-web".to_owned(),
            issue: 12,
        })
    );
    for command in [
        "factory question other 12",
        "factory question acme-web 0",
        "factory question acme-web 012",
        "factory question acme-web 1234567890",
        "factory question acme-web",
        "factory question acme-web 12 --json",
        "factory question acme-web 12;reboot",
        "factory question acme-web  12",
    ] {
        assert!(parse(command, &c).is_err(), "{command:?} was taken");
    }
}

/// `tehas question` runs as the factory's user, and the gate prints what it
/// said as an outcome, exit 0: the question with its choices, or nothing
/// waiting for tehas's 3. Any other exit, or a question that does not read
/// or is another issue's, exits 1 and prints nothing.
#[test]
fn gate_question_runs_tehas_question_as_the_factorys_user_and_settles_its_exit() {
    use factory_api::factory::{Choice, QuestionOutcome};
    let plan = factory_api::question_plan();
    let asked = "factory question acme-web 12";
    let ((code, out, err), ran) = gate_on_incus(asked, plan, 0);
    assert_eq!(code, 0, "{err}");
    assert_eq!(ran[0], "exec");
    assert_eq!(ran[1], "acme-web");
    assert!(ran.iter().any(|a| a == "/usr/sbin/runuser"), "{ran:?}");
    let tehas = ran
        .iter()
        .position(|a| a.ends_with("/tehas/bin/tehas"))
        .unwrap();
    assert_eq!(ran[tehas + 1..], ["question", "12", "--json"]);
    let Ok(QuestionOutcome::Waits { question }) = serde_json::from_str(out.trim()) else {
        panic!("not a waiting question: {out}");
    };
    let words: Vec<Choice> = question
        .choices()
        .iter()
        .map(|c| c.choice().clone())
        .collect();
    assert_eq!(words, [Choice::Option(1), Choice::Update, Choice::End]);
    assert!(err.contains(&format!("{asked:?}: 3 choices")), "{err}");
    let ((code, out, err), _) = gate_on_incus(asked, "", 3);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        serde_json::from_str::<QuestionOutcome>(out.trim()).unwrap(),
        QuestionOutcome::NothingWaits
    );
    let other = plan.replace(r#""issue": 12"#, r#""issue": 13"#);
    for (stdout, status) in [
        (plan, 1),
        (plan, 64),
        (plan, 78),
        ("", 0),
        ("{}", 0),
        (other.as_str(), 0),
    ] {
        let ((code, out, err), _) = gate_on_incus(asked, stdout, status);
        assert_eq!(code, 1, "{status} {stdout}: {err}");
        assert!(out.is_empty(), "{out}");
        assert!(err.contains("failed"), "{err}");
    }
}

/// An answer in words comes on the gate's standard input and goes on to
/// `tehas answer --text -` on the machine's, never in an argument. Words
/// tehas would refuse stop at the gate, with nothing run.
#[test]
fn gate_answer_in_words_passes_them_on_standard_input() {
    use factory_api::factory::{AnswerOutcome, TEXT_MAX};
    let printed = factory_api::answer_option()
        .replace(r#""choice": "option""#, r#""choice": "text""#)
        .replace(r#""option": 2"#, r#""option": null"#);
    let asked = "factory answer acme-web 12 --text - --by alice";
    let words = "Yes, both, and the ball stays round.";
    let ((code, out, err), ran, read) = gate_on_incus_with(asked, &printed, 0, words.as_bytes());
    assert_eq!(code, 0, "{err}");
    let tehas = ran
        .iter()
        .position(|a| a.ends_with("/tehas/bin/tehas"))
        .unwrap();
    assert_eq!(
        ran[tehas + 1..],
        ["answer", "12", "--text", "-", "--by", "alice", "--json"]
    );
    assert_eq!(read, words.as_bytes());
    assert!(!ran.iter().any(|a| a.contains("ball")), "{ran:?}");
    assert_eq!(
        serde_json::from_str::<AnswerOutcome>(out.trim()).unwrap(),
        AnswerOutcome::Recorded { replaced: true }
    );
    assert!(
        !err.contains("ball"),
        "the words stay out of the log: {err}"
    );
    let over = vec![b'a'; TEXT_MAX + 1];
    for refused in [&b""[..], &[0xff, 0xfe][..], &over[..]] {
        let ((code, out, err), ran, _) = gate_on_incus_with(asked, &printed, 0, refused);
        assert_eq!(code, 77, "{err}");
        assert!(out.is_empty() && ran.is_empty(), "{out} {ran:?}");
    }
    let at_most = vec![b'a'; TEXT_MAX];
    let ((code, _, err), _, read) = gate_on_incus_with(asked, &printed, 0, &at_most);
    assert_eq!(code, 0, "{err}");
    assert_eq!(read.len(), TEXT_MAX);
}

/// `tehas answer` runs as the factory's user, and the gate prints what it
/// said as an outcome, exit 0, since tehas's 78, 3, 64 and 1 mean something
/// else from the gate. An exit tehas does not name, or an answer that is not
/// the one asked, exits 1 and prints nothing.
#[test]
fn gate_answer_runs_tehas_answer_as_the_factorys_user_and_settles_its_exit() {
    use factory_api::factory::AnswerOutcome;
    let sample = factory_api::answer_sample();
    let asked = "factory answer acme-web 12 retry --by alice";
    let ((code, out, err), ran) = gate_on_incus(asked, sample, 0);
    assert_eq!(code, 0, "{err}");
    assert_eq!(ran[0], "exec");
    assert_eq!(ran[1], "acme-web");
    assert!(ran.iter().any(|a| a == "/usr/sbin/runuser"), "{ran:?}");
    let tehas = ran
        .iter()
        .position(|a| a.ends_with("/tehas/bin/tehas"))
        .unwrap();
    assert_eq!(
        ran[tehas + 1..],
        ["answer", "12", "retry", "--by", "alice", "--json"]
    );
    let o: AnswerOutcome = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(o, AnswerOutcome::Recorded { replaced: false });
    assert!(err.contains(&format!("{asked:?}: recorded")), "{err}");
    for (status, want) in [
        (78, AnswerOutcome::NotAllowed),
        (3, AnswerOutcome::NothingWaits),
        (64, AnswerOutcome::BadArgument),
        (1, AnswerOutcome::StoreFailed),
    ] {
        let ((code, out, err), _) = gate_on_incus(asked, "", status);
        assert_eq!(code, 0, "{status}: {err}");
        assert_eq!(
            serde_json::from_str::<AnswerOutcome>(out.trim()).unwrap(),
            want
        );
    }
    let other = sample.replace(r#""issue": 12"#, r#""issue": 13"#);
    for (stdout, status) in [
        (sample, 2),
        (sample, 77),
        ("", 0),
        ("{}", 0),
        (other.as_str(), 0),
    ] {
        let ((code, out, err), _) = gate_on_incus(asked, stdout, status);
        assert_eq!(code, 1, "{status} {stdout}: {err}");
        assert!(out.is_empty(), "{out}");
        assert!(err.contains("failed"), "{err}");
    }
}

/// The word that Caddy sends the workshop is in no output of the status in
/// any of its forms, nor in a dry run of the cleaner, and neither asks the
/// workshop's machine for it.
#[test]
fn no_status_and_no_dry_run_says_the_proxys_word() {
    let d = dir();
    let repo = settings_repo(&d, true);
    let state = d.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("status.json"),
        r#"{"at":1763000000,"pools":[],"lines":[]}"#,
    )
    .unwrap();
    let records = d.path().join("records.jsonl");
    std::fs::write(&records, "").unwrap();
    let asked = d.path().join("asked");
    // The machine answers a question about its secrets with the word.
    let machine = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n\
         case \"$*\" in *secrets*|*{}*) echo 5ecre7; exit 0;; esac\n\
         echo 'not in this test' >&2\nexit 1\n",
        asked.display(),
        settings::bridge::CALLER_WORD
    );
    let (bin, _) = fake_bin_with(&d, &machine);
    let status: &[&Path] = &[Path::new("status"), Path::new("--repo"), &repo];
    let gate: &[&Path] = &[Path::new("millwright-gate"), Path::new("--repo"), &repo];
    let with = [Path::new("--records"), &records];
    let runs: [(&[&Path], &[&Path], &str); 7] = [
        (status, &[], ""),
        (status, &with, ""),
        (status, &[Path::new("--json")], ""),
        (status, &[Path::new("--line")], ""),
        (gate, &[], "status --json"),
        (gate, &[], "factory status acme-web"),
        (gate, &[], "factory clean acme-web --dry-run"),
    ];
    for (command, more, request) in runs {
        std::fs::write(&asked, "").unwrap();
        let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(command)
            .args([Path::new("--state"), &state])
            .args(more)
            .env("SSH_ORIGINAL_COMMAND", request)
            .env("PATH", on_path(&bin))
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        let said = String::from_utf8_lossy(&said);
        let asked = std::fs::read_to_string(&asked).unwrap();
        assert!(!said.is_empty(), "{more:?} {request}");
        assert!(!said.contains("5ecre7"), "{more:?} {request}: {said}");
        assert!(!said.contains("usage:"), "{more:?} {request}: {said}");
        assert!(!asked.contains(settings::bridge::CALLER_WORD), "{asked}");
        assert!(!request.contains("dry") || !asked.is_empty(), "{said}");
    }
}
