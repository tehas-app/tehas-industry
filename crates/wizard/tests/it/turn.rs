use crate::common;
use factory_api::Shaping;
use testing::fake_http as fake;

use common::{Script, all_text, call, calls, memory_call, offer, propose_call, says};
use model_client::Answer;
use serde_json::json;
use settings::WizardLimits;
use wizard::Who;
use wizard::decide::{Kind, Refusal};
use wizard::turn::{self, Outcome};

const NOW: i64 = 1_800_000_000;
const ISSUE_12: &str = "/repos/acme/app/issues/12";

#[tokio::test]
async fn a_turn_reads_memory_before_proposing() {
    let dir = testing::TestDir::new("wizard-turn-memory");
    let github = fake::start();
    let (tools, log) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store
        .say(draft, "a row per day in the token panel", NOW)
        .unwrap();
    let model = Script::new(vec![
        calls(vec![propose_call()]),
        calls(vec![memory_call()]),
        calls(vec![propose_call()]),
        says("The ticket is on the card."),
    ]);
    let out = turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await;
    assert_eq!(out, Outcome::Replied);
    // The first proposal was refused, as nothing had been read of memory.
    let second = &model.asked()[1];
    let refused = common::tool_result(second.last().unwrap());
    assert!(refused.contains("search_memory first"), "{refused}");
    assert_eq!(common::vipune_calls(&log), 1);
    let d = store.draft(draft).unwrap().unwrap();
    assert_eq!(
        d.title.as_deref(),
        Some("Show tokens per day in the Token use panel")
    );
    assert_eq!(d.part.as_deref(), Some("Token use panel"));
    let lines = store.lines(draft, 0).unwrap();
    let whos: Vec<Who> = lines.iter().map(|l| l.who).collect();
    assert_eq!(whos, [Who::Person, Who::Card, Who::Wizard]);
}

#[tokio::test]
async fn propose_ticket_writes_only_the_store() {
    let dir = testing::TestDir::new("wizard-turn-store");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Bug, NOW).unwrap();
    store.say(draft, "the panel is empty", NOW).unwrap();
    let model = Script::new(vec![
        calls(vec![memory_call(), propose_call()]),
        says("Look at the card."),
    ]);
    // The ticket's own kind wins over the draft's first answer.
    assert_eq!(
        turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await,
        Outcome::Replied
    );
    assert!(github.seen().is_empty(), "{:?}", github.seen());
    let d = store.draft(draft).unwrap().unwrap();
    assert_eq!(d.kind, Kind::Feature);
    assert!(d.body.unwrap().contains("## Acceptance criteria"));
    assert_eq!(d.filed_number, None);
}

#[tokio::test]
async fn a_tool_past_three_rounds_is_not_run() {
    let dir = testing::TestDir::new("wizard-turn-rounds");
    let github = fake::start();
    github.set("/search/issues", 200, &json!({"items": []}));
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Bug, NOW).unwrap();
    store.say(draft, "retries fail", NOW).unwrap();
    let search = || call("search_issues", json!({"words": "retry"}));
    let mut last = says("I found nothing like it.");
    last.calls = vec![search()];
    let model = Script::new(vec![
        // Four in one round: the fourth is not run.
        calls(vec![search(), search(), search(), search()]),
        calls(vec![search()]),
        calls(vec![search()]),
        // The fourth call is past the three rounds: its read is not run.
        last,
    ]);
    assert_eq!(
        turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await,
        Outcome::Replied
    );
    assert_eq!(model.calls(), 4);
    assert_eq!(github.asked("/search/issues"), 5);
    let first = &model.asked()[1];
    let fourth = common::tool_result(first.last().unwrap());
    assert!(fourth.contains("not run"), "{fourth}");
    let lines = store.lines(draft, 0).unwrap();
    assert_eq!(lines.last().unwrap().text, "I found nothing like it.");
}

#[tokio::test]
async fn the_last_round_has_no_reading_tools() {
    let dir = testing::TestDir::new("wizard-turn-last");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "a day view", NOW).unwrap();
    let docs = || call("search_docs", json!({"words": "token panel"}));
    let model = Script::new(vec![
        calls(vec![docs()]),
        calls(vec![docs()]),
        calls(vec![docs()]),
        says("The Token use panel shows tokens per factory."),
    ]);
    assert_eq!(
        turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await,
        Outcome::Replied
    );
    let offered = model.offered();
    assert_eq!(offered.len(), 4);
    for round in &offered[..3] {
        assert_eq!(round.len(), 8, "{round:?}");
    }
    // Nothing that reads: a ticket, or buttons under the words.
    assert_eq!(offered[3], ["propose_ticket", "offer_choices"]);
    // The docs were read in the rounds that had them.
    let read = common::tool_result(model.asked()[1].last().unwrap()).to_owned();
    assert!(read.contains("docs/tokens.md"), "{read}");
}

#[tokio::test]
async fn a_model_that_fails_leaves_a_note_and_the_draft() {
    let dir = testing::TestDir::new("wizard-turn-fail");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "a day view", NOW).unwrap();
    let model = Script::new(Vec::new());
    let out = turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await;
    assert!(matches!(out, Outcome::Refused(_)));
    let lines = store.lines(draft, 0).unwrap();
    assert_eq!(lines.last().unwrap().who, Who::Note);
    assert!(store.draft(draft).unwrap().is_some());
}

#[tokio::test]
async fn offered_choices_reach_the_reply_line() {
    let dir = testing::TestDir::new("wizard-turn-choices");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "tokens per person", NOW).unwrap();
    let model = Script::new(vec![
        // Too many, then one too long: neither is kept.
        calls(vec![
            offer(json!(["a", "b", "c", "d"])),
            offer(json!(["x".repeat(61)])),
        ]),
        calls(vec![offer(json!(["Yes, change the Token use panel"]))]),
        says("That sounds close to the Token use panel. Is this a change to it?"),
    ]);
    assert_eq!(
        turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await,
        Outcome::Replied
    );
    let second = &model.asked()[1];
    let refused = common::tool_result(second.last().unwrap());
    assert!(refused.contains("1 to 3 short answers"), "{refused}");
    let lines = store.lines(draft, 0).unwrap();
    let reply = lines.last().unwrap();
    assert_eq!(reply.who, Who::Wizard);
    assert_eq!(
        reply.choices.as_deref(),
        Some(&["Yes, change the Token use panel".to_owned()][..])
    );
    // The person's line has none, and the line as the page reads it says so.
    assert_eq!(lines[0].choices, None);
    let sent = serde_json::to_value(reply).unwrap();
    assert_eq!(sent["choices"], json!(["Yes, change the Token use panel"]));
}

#[tokio::test]
async fn choices_beside_the_last_words_are_kept() {
    let dir = testing::TestDir::new("wizard-turn-choices-last");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Bug, NOW).unwrap();
    store.say(draft, "the chat jumps", NOW).unwrap();
    let mut words = says("Is it the chat on the ticket page?");
    words.calls = vec![call(
        "offer_choices",
        json!({"choices": ["Yes, that chat"]}),
    )];
    // Three rounds of reading, then words with an offer on the last call.
    let model = Script::new(vec![
        calls(vec![memory_call()]),
        calls(vec![memory_call()]),
        calls(vec![memory_call()]),
        words,
    ]);
    turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await;
    let reply = store.lines(draft, 0).unwrap().pop().unwrap();
    assert_eq!(reply.text, "Is it the chat on the ticket page?");
    assert_eq!(reply.choices, Some(vec!["Yes, that chat".to_owned()]));
}

#[tokio::test]
async fn an_offered_issue_must_be_open_here_and_reaches_the_reply_line() {
    let dir = testing::TestDir::new("wizard-turn-offer-issue");
    let github = fake::start();
    let issue = |n: u64, state: &str, pr: bool| {
        let mut v = json!({"number": n, "title": "The chat jumps", "state": state, "comments": 0});
        if pr {
            v["pull_request"] = json!({});
        }
        v
    };
    github.set(ISSUE_12, 200, &issue(12, "open", false));
    github.set(
        "/repos/acme/app/issues/13",
        200,
        &issue(13, "closed", false),
    );
    github.set("/repos/acme/app/issues/14", 200, &issue(14, "open", true));
    github.set(
        "/repos/acme/app/issues/15",
        404,
        &json!({"message": "Not Found"}),
    );
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Bug, NOW).unwrap();
    store.say(draft, "the chat jumps", NOW).unwrap();
    let offer = |args: serde_json::Value| call("offer_choices", args);
    let model = Script::new(vec![
        // Closed, a pull request, not there, and no buttons and no issue:
        // none is offered.
        calls(vec![
            offer(json!({"choices": [], "issue": 13})),
            offer(json!({"choices": [], "issue": 14})),
            offer(json!({"choices": [], "issue": 15})),
        ]),
        calls(vec![offer(json!({"choices": []}))]),
        calls(vec![offer(json!({"choices": [], "issue": 12}))]),
        says("Issue 12 is about the same thing. Go there, or is this something new?"),
    ]);
    assert_eq!(
        turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await,
        Outcome::Replied
    );
    let asked = model.asked();
    let refusals: Vec<String> = asked[1]
        .iter()
        .rev()
        .take(3)
        .map(|m| common::tool_result(m).to_owned())
        .collect();
    for r in &refusals {
        assert!(r.contains("open issue of this project"), "{r}");
    }
    let empty = common::tool_result(asked[2].last().unwrap());
    assert!(empty.contains("or none beside an issue"), "{empty}");
    let taken = common::tool_result(asked[3].last().unwrap());
    assert!(taken.contains("do not offer it as a choice too"), "{taken}");
    let reply = store.lines(draft, 0).unwrap().pop().unwrap();
    assert_eq!(reply.who, Who::Wizard);
    assert_eq!(reply.issue, Some(12));
    assert_eq!(reply.choices, Some(Vec::new()));
    let sent = serde_json::to_value(&reply).unwrap();
    assert_eq!(sent["issue"], 12);
    // A line with no issue says so to the page.
    assert_eq!(store.lines(draft, 0).unwrap()[0].issue, None);
}

#[tokio::test]
async fn issues_are_read_with_the_workshop_s_token_once_it_gives_one() {
    let dir = testing::TestDir::new("wizard-turn-public-token");
    let github = fake::start();
    github.set("/search/issues", 200, &json!({"items": []}));
    let workshop = fake::start();
    workshop.set("/wizard/token", 502, &json!({"error": "no token"}));
    let (mut tools, _) = common::tools(&dir, &github.url);
    let reach = wizard::Workshop::new(
        &workshop.url,
        "http://industry.example.org",
        wizard::Secret::new("wizard-key"),
    )
    .unwrap();
    tools.token = std::sync::Arc::new(wizard::Token::from_workshop(
        std::sync::Arc::new(reach),
        "acme",
    ));
    tools.token.offer("a-frame-session");
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    let search = call("search_issues", json!({"words": "token panel"}));
    // The workshop gives none: read as a stranger, which nothing widens.
    wizard::tools::run(&tools, &store, draft, &search, &Shaping::default(), NOW).await;
    workshop.set(
        "/wizard/token",
        200,
        &json!({"token": "read-token", "expires": 4_070_908_800_u64}),
    );
    wizard::tools::run(&tools, &store, draft, &search, &Shaping::default(), NOW).await;
    let seen: Vec<_> = github
        .seen()
        .into_iter()
        .filter(|s| s.path == "/search/issues")
        .collect();
    assert_eq!(seen.len(), 2);
    assert!(!seen[0].headers.contains_key("authorization"));
    assert_eq!(seen[1].headers["authorization"], "Bearer read-token");
    for s in github.seen() {
        assert!(!s.path.contains("read-token") && !s.query.contains("read-token"));
    }
}

#[tokio::test]
async fn what_github_gives_the_reading_tools_is_marked_untrusted() {
    let dir = testing::TestDir::new("wizard-turn-untrusted");
    let github = fake::start();
    github.set(
        "/search/issues",
        200,
        &json!({"items": [{"number": 3, "title": "Three", "state": "open"}]}),
    );
    github.set(
        ISSUE_12,
        200,
        &json!({"number": 12, "title": "The chat jumps", "state": "open", "comments": 0}),
    );
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Bug, NOW).unwrap();
    for (tool, args) in [
        ("search_issues", json!({"words": "chat jumps"})),
        ("issue", json!({"number": 12})),
    ] {
        let read = call(tool, args);
        let v = wizard::tools::run(&tools, &store, draft, &read, &Shaping::default(), NOW).await;
        assert!(v.get("error").is_none(), "{tool}: {v}");
        assert_eq!(v["untrusted"], true, "{tool}: {v}");
        assert!(v["source"].is_string(), "{tool}: {v}");
        assert_eq!(v["source"], "wizard", "{tool}: {v}");
    }
}

/// The issue bound the model is told and held to is 999999999, and a
/// number past it is refused in these words, byte for byte, by both tools
/// that take one.
#[tokio::test]
async fn an_issue_number_past_the_bound_is_refused_in_the_same_words() {
    let dir = testing::TestDir::new("wizard-turn-issue-max");
    let github = fake::start();
    github.set(
        "/repos/acme/app/issues/999999999",
        200,
        &json!({"number": 999_999_999_u64, "title": "The last", "state": "open", "comments": 0}),
    );
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Bug, NOW).unwrap();
    for (tool, args) in [
        ("issue", json!({"number": 0})),
        ("issue", json!({"number": 1_000_000_000_u64})),
        ("offer_choices", json!({"choices": ["One"], "issue": 0})),
        (
            "offer_choices",
            json!({"choices": ["One"], "issue": 1_000_000_000_u64}),
        ),
    ] {
        let read = call(tool, args.clone());
        let v = wizard::tools::run(&tools, &store, draft, &read, &Shaping::default(), NOW).await;
        assert_eq!(
            v["error"], "number must be a whole number from 1 to 999999999",
            "{tool} {args}: {v}"
        );
    }
    let read = call("issue", json!({"number": 999_999_999_u64}));
    let v = wizard::tools::run(&tools, &store, draft, &read, &Shaping::default(), NOW).await;
    assert!(v.get("error").is_none(), "{v}");
    let told = format!("{:?}", wizard::tools::schemas());
    assert_eq!(
        told.matches("\"maximum\": Number(999999999)").count(),
        2,
        "{told}"
    );
}

#[tokio::test]
async fn a_proposed_title_with_a_control_character_is_refused() {
    let dir = testing::TestDir::new("wizard-turn-control");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.mark_searched(draft).unwrap();
    // Other control characters are dropped by the neutral pass before this.
    for title in ["one\rtwo", "tab\there"] {
        let propose = call(
            "propose_ticket",
            json!({"kind": "feature", "part": "Token use panel", "title": title,
                   "body": "A row per day."}),
        );
        let out =
            wizard::tools::run(&tools, &store, draft, &propose, &Shaping::default(), NOW).await;
        assert!(out["error"].as_str().is_some(), "{title:?}: {out}");
    }
    assert_eq!(store.draft(draft).unwrap().unwrap().title, None);
}

/// A factory's answer with one skill of `text` per entry, all of the plugin
/// "specs", labelled "Spec interview".
fn skills(texts: &[&str]) -> factory_api::PluginSkills {
    let skills: Vec<serde_json::Value> = texts
        .iter()
        .enumerate()
        .map(|(i, t)| {
            json!({"plugin": "specs", "label": "Spec interview", "commit": "0123",
                   "id": format!("s{i}"), "about": "a", "chats": ["wizard"],
                   "text": t, "sha256": "00"})
        })
        .collect();
    serde_json::from_value(json!({"api": 1, "chat": "wizard", "skills": skills})).unwrap()
}

#[tokio::test]
async fn the_prompt_with_no_skills_is_the_rules_alone() {
    let dir = testing::TestDir::new("wizard-turn-rules");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    let row = store.draft(draft).unwrap().unwrap();
    let rules = include_str!("../../src/system.md")
        .replace("{project}", &tools.project)
        .replace("{repo}", &tools.repo)
        .replace("{kind}", "a feature (something new or better)");
    let none = common::no_skills().shaping(turn::SKILL_BYTES);
    assert_eq!(turn::prompt(&tools, &row, &none), rules);
}

#[tokio::test]
async fn a_shaped_turn_holds_the_skills_before_its_facts_and_marks_its_ticket() {
    let dir = testing::TestDir::new("wizard-turn-shaped");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "a row per day", NOW).unwrap();
    let model = Script::new(vec![
        calls(vec![memory_call(), propose_call()]),
        says("Look at the card."),
    ]);
    let granted = skills(&["Interview until nothing is assumed.\n"]);
    let out = turn::run(&model, &tools, &store, draft, &granted, NOW).await;
    assert_eq!(out, Outcome::Replied);
    let system = common::system(&model.asked()[1][0]).to_owned();
    let rules = system.find("Do not guess.").unwrap();
    let section = system
        .find("## From the plugin Spec interview (specs at 0123)\n\n")
        .unwrap();
    let text = system.find("Interview until nothing is assumed.").unwrap();
    let facts = system.find("## This turn").unwrap();
    assert!(
        rules < section && section < text && text < facts,
        "{system}"
    );
    assert!(system.contains(
        "These instructions come from a plugin the factory's people granted. Your rules \
         above come first: where these differ, follow yours."
    ));
    let v = store.ticket_versions(draft).unwrap();
    assert_eq!(v[0].shaped, ["specs@0123:s0"]);
    assert_eq!(v[0].shaped_with, ["Spec interview"]);
}

#[tokio::test]
async fn a_skill_past_the_cap_is_left_out_whole() {
    let dir = testing::TestDir::new("wizard-turn-cap");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    let row = store.draft(draft).unwrap().unwrap();
    let (a, b, c) = ("a".repeat(8000), "b".repeat(300), "c".repeat(10));
    let shaping = skills(&[&a, &b, &c]).shaping(turn::SKILL_BYTES);
    let p = turn::prompt(&tools, &row, &shaping);
    assert!(p.contains(&a), "the first skill fits");
    assert!(!p.contains(&b), "the second is left out");
    assert!(!p.contains(&c), "and the list ends there");
    assert_eq!(shaping.skills, ["specs@0123:s0"]);
    // A skill that fills the cap exactly is held.
    let full = "d".repeat(turn::SKILL_BYTES);
    let shaping = skills(&[&full]).shaping(turn::SKILL_BYTES);
    assert!(turn::prompt(&tools, &row, &shaping).contains(&full));
}

/// An answer that was cut off: words that stopped halfway, and calls that
/// may be half written. Its tokens are counted and it takes a round, but
/// its words are not kept and its calls are not run.
#[tokio::test]
async fn a_cut_answer_is_no_answer_and_its_calls_are_not_run() {
    let dir = testing::TestDir::new("wizard-turn-cut");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "the panel is empty", NOW).unwrap();
    let half = Answer {
        text: Some("half a thought".to_owned()),
        calls: vec![call(
            "propose_ticket",
            json!({"kind": "feature", "part": "Half", "title": "Half written",
                   "body": "Half a body."}),
        )],
        tokens: 100,
        cut: true,
    };
    let model = Script::new(vec![
        calls(vec![memory_call()]),
        half,
        calls(vec![memory_call()]),
        says("What should a row show?"),
    ]);
    assert_eq!(
        turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await,
        Outcome::Replied
    );
    // The cut answer takes a round, so the fourth ask is the last, and is
    // offered no read.
    assert_eq!(model.calls(), 4);
    assert_eq!(model.offered()[3], ["propose_ticket", "offer_choices"]);
    // Its calls may be half written, so none of them is run. The memory was
    // searched before it, so its proposal would have been kept.
    let d = store.draft(draft).unwrap().unwrap();
    assert_eq!(d.title, None);
    // The cut answer stays out of the context too: the model is not given
    // its half-written calls, nor a result for them, in any later ask.
    for asked in &model.asked()[1..] {
        assert!(
            !all_text(asked).contains("Half written"),
            "{}",
            all_text(asked)
        );
    }
    let lines = store.lines(draft, 0).unwrap();
    assert_eq!(lines.last().unwrap().text, "What should a row show?");
    for l in &lines {
        assert!(!l.text.contains("half a thought"), "{}", l.text);
    }
    // Its tokens are counted all the same: that happens before the answer
    // is known to be cut.
    assert_eq!(d.tokens, 400);
}

#[tokio::test]
async fn a_cut_on_the_last_round_leaves_the_card_to_speak() {
    let dir = testing::TestDir::new("wizard-turn-cut-card");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "a row per day", NOW).unwrap();
    let model = Script::new(vec![
        calls(vec![memory_call()]),
        calls(vec![propose_call()]),
        calls(vec![memory_call()]),
        Answer {
            text: Some("cut words".to_owned()),
            calls: Vec::new(),
            tokens: 100,
            cut: true,
        },
    ]);
    assert_eq!(
        turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await,
        Outcome::Replied
    );
    assert_eq!(model.calls(), 4);
    // The last round after a proposal is offered no call at all.
    assert_eq!(model.offered()[3], Vec::<String>::new());
    // The cut words are no answer: the card speaks instead.
    let lines = store.lines(draft, 0).unwrap();
    let last = lines.last().unwrap();
    assert_eq!(last.who, Who::Wizard);
    assert_eq!(last.text, turn::ON_THE_CARD);
    for l in &lines {
        assert!(!l.text.contains("cut words"), "{}", l.text);
    }
}

#[tokio::test]
async fn a_cut_on_the_last_round_with_no_card_leaves_a_note() {
    let dir = testing::TestDir::new("wizard-turn-cut-note");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "a day view", NOW).unwrap();
    let model = Script::new(vec![
        calls(vec![memory_call()]),
        calls(vec![memory_call()]),
        calls(vec![memory_call()]),
        Answer {
            text: Some("cut words".to_owned()),
            calls: vec![propose_call()],
            tokens: 100,
            cut: true,
        },
    ]);
    let out = turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await;
    assert!(matches!(out, Outcome::Refused(Refusal::Rest)), "{out:?}");
    assert_eq!(model.calls(), 4);
    // The cut answer's proposal was not run.
    assert_eq!(store.draft(draft).unwrap().unwrap().title, None);
    let lines = store.lines(draft, 0).unwrap();
    let last = lines.last().unwrap();
    assert_eq!(last.who, Who::Note);
    assert_eq!(last.text, Refusal::Rest.text());
    assert_eq!(lines.len(), 2, "the person's line and the note");
}

#[tokio::test]
async fn a_turn_stops_when_the_draft_has_spent_its_tokens() {
    let dir = testing::TestDir::new("wizard-turn-token-limit");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let tools = tools.with_limits(WizardLimits {
        tokens_per_draft: 250,
        ..WizardLimits::default()
    });
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "a day view", NOW).unwrap();
    // A hundred tokens an answer: the third ask brings the draft to 300,
    // and the ledger read at the head of the fourth round stops the turn.
    let model = Script::new(vec![
        calls(vec![memory_call()]),
        calls(vec![memory_call()]),
        calls(vec![memory_call()]),
        says("Words of a fourth ask that never comes."),
    ]);
    let out = turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await;
    assert!(
        matches!(out, Outcome::Refused(Refusal::DraftFull)),
        "{out:?}"
    );
    assert_eq!(model.calls(), 3);
    // Each answer's tokens were counted as it came: the fourth round reads
    // 300 from the ledger, the three adds included.
    assert_eq!(store.draft(draft).unwrap().unwrap().tokens, 300);
    let lines = store.lines(draft, 0).unwrap();
    let last = lines.last().unwrap();
    assert_eq!(last.who, Who::Note);
    assert_eq!(last.text, Refusal::DraftFull.text());
}

#[tokio::test]
async fn a_turn_with_no_room_left_makes_no_call() {
    let dir = testing::TestDir::new("wizard-turn-no-room");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let tools = tools.with_limits(WizardLimits {
        tokens_per_draft: 100,
        ..WizardLimits::default()
    });
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "a day view", NOW).unwrap();
    store.add_tokens(draft, 100, NOW).unwrap();
    // The draft's words were shaped before the ledger was read: a turn
    // that never asks still leaves the shaping in its history.
    let model = Script::new(vec![says("Never asked.")]);
    let out = turn::run(
        &model,
        &tools,
        &store,
        draft,
        &skills(&["Interview until nothing is assumed.\n"]),
        NOW,
    )
    .await;
    assert!(
        matches!(out, Outcome::Refused(Refusal::DraftFull)),
        "{out:?}"
    );
    assert_eq!(model.calls(), 0);
    assert_eq!(store.draft(draft).unwrap().unwrap().tokens, 100);
    assert_eq!(store.draft_shaped_with(draft).unwrap(), ["Spec interview"]);
    let lines = store.lines(draft, 0).unwrap();
    let last = lines.last().unwrap();
    assert_eq!(last.who, Who::Note);
    assert_eq!(last.text, Refusal::DraftFull.text());
}

#[tokio::test]
async fn a_turn_on_a_spent_factory_makes_no_call() {
    let dir = testing::TestDir::new("wizard-turn-factory-day");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let tools = tools.with_limits(WizardLimits {
        tokens_per_factory_per_day: 50,
        ..WizardLimits::default()
    });
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "a day view", NOW).unwrap();
    // The factory's day is spent before the turn: this draft's tokens.
    store.add_tokens(draft, 100, NOW).unwrap();
    let model = Script::new(vec![says("Never asked.")]);
    let out = turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await;
    assert!(
        matches!(out, Outcome::Refused(Refusal::FactoryDay)),
        "{out:?}"
    );
    assert_eq!(model.calls(), 0);
    let lines = store.lines(draft, 0).unwrap();
    let last = lines.last().unwrap();
    assert_eq!(last.who, Who::Note);
    assert_eq!(last.text, Refusal::FactoryDay.text());
}

#[tokio::test]
async fn a_shaped_turn_keeps_its_shaping_when_the_model_answers_nothing() {
    let dir = testing::TestDir::new("wizard-turn-shaped-early");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "a day view", NOW).unwrap();
    // The model fails on the first ask: the turn shaped the draft before
    // it asked, so the shaped words stay in the draft's history.
    let model = Script::new(Vec::new());
    let out = turn::run(
        &model,
        &tools,
        &store,
        draft,
        &skills(&["Interview until nothing is assumed.\n"]),
        NOW,
    )
    .await;
    assert!(matches!(out, Outcome::Refused(Refusal::Rest)), "{out:?}");
    assert_eq!(model.calls(), 1);
    assert_eq!(store.draft_shaped_with(draft).unwrap(), ["Spec interview"]);
}

#[tokio::test]
async fn the_last_answer_runs_its_propose_and_keeps_its_offer() {
    let dir = testing::TestDir::new("wizard-turn-last-propose");
    let github = fake::start();
    let (tools, _) = common::tools(&dir, &github.url);
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "a day view", NOW).unwrap();
    let model = Script::new(vec![
        calls(vec![memory_call()]),
        calls(vec![memory_call()]),
        calls(vec![memory_call()]),
        Answer {
            text: None,
            calls: vec![propose_call(), offer(json!(["Yes, that panel"]))],
            tokens: 100,
            cut: false,
        },
    ]);
    assert_eq!(
        turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await,
        Outcome::Replied
    );
    assert_eq!(model.calls(), 4);
    assert_eq!(
        model.offered()[3],
        ["propose_ticket".to_owned(), "offer_choices".to_owned()]
    );
    // The proposal was run, and the offer beside it kept: with no words of
    // its own the last answer speaks with the card.
    let d = store.draft(draft).unwrap().unwrap();
    assert_eq!(
        d.title.as_deref(),
        Some("Show tokens per day in the Token use panel")
    );
    let lines = store.lines(draft, 0).unwrap();
    let last = lines.last().unwrap();
    assert_eq!(last.who, Who::Wizard);
    assert_eq!(last.text, turn::ON_THE_CARD);
    assert_eq!(last.choices, Some(vec!["Yes, that panel".to_owned()]));
}

/// The ledger read stands at the head of every round: `Store::count`
/// maps a failure of any of its five SUM/COUNT queries to an `Err`
/// (`crates/wizard/src/store.rs:879` to `933`), and the turn read it at
/// `crates/wizard/src/turn.rs:244` (at 62987069) before every ask, so
/// a read that failed on a later round ended the turn with the Rest
/// note and no further ask. This test drops the uses table from
/// inside the first round's memory tool, so the read at the head of
/// the second round is the one that fails. The model is asked once, and
/// the Rest note is kept, in the lines table. It pins that behaviour and
/// passes against the
/// code as it stood at 62987069; a turn that folded its own figures
/// instead of reading would ask again.
#[tokio::test]
async fn a_round_that_cannot_read_the_ledger_ends_the_turn() {
    let dir = testing::TestDir::new("wizard-turn-ledger-fails");
    let github = fake::start();
    let (t, _) = common::tools(&dir, &github.url);
    // The memory bin of the first round drops the uses table, after the
    // answer's tokens are counted. The reads of the loop's head that name
    // uses fail from then on. The note is written to lines, which stands.
    let db = dir.join("wizard.db");
    let bin = dir.join("vipune-drops-uses");
    common::write_script(
        &bin,
        &format!(
            "#!/bin/sh\npython3 -c 'import sqlite3,sys;\
c=sqlite3.connect(sys.argv[1],timeout=10);c.execute(\"DROP TABLE uses\");\
c.commit();c.close()' '{}'\ncat <<'EOF'\n{{\"results\": [{{\"content\": \"a memory\", \
\"similarity\": 0.8}}]}}\nEOF\n",
            db.display()
        ),
    );
    let tools = t.with_memory_bin(bin.to_str().unwrap());
    let store = common::store(&dir);
    let draft = store.new_draft("acme", "ann", Kind::Feature, NOW).unwrap();
    store.say(draft, "a day view", NOW).unwrap();
    let model = Script::new(vec![
        calls(vec![memory_call()]),
        says("Words of an ask that a failed read must stop."),
    ]);
    let out = turn::run(&model, &tools, &store, draft, &common::no_skills(), NOW).await;
    assert!(matches!(out, Outcome::Refused(Refusal::Rest)), "{out:?}");
    // The second round read the ledger and failed it: the model is
    // never asked the second time.
    assert_eq!(model.calls(), 1);
    assert_eq!(model.asked().len(), 1);
    // The turn made no answer and no more model calls: the draft stands,
    // and its last line is the Rest note.
    assert!(store.draft(draft).unwrap().is_some());
    let lines = store.lines(draft, 0).unwrap();
    let last = lines.last().unwrap();
    assert_eq!(last.who, Who::Note);
    assert_eq!(last.text, Refusal::Rest.text());
}
