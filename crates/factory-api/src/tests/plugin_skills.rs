//! `tehas plugin skills --chat <c> --json`: the arguments industry builds and
//! what its answer and exits mean. `tests/fixtures/plugin-skills.json` is
//! tehas's `api/plugin-skills.sample.json` at commit 68ffab1d; the vendored
//! release predates it, so it is copied here; copy it again from the tag
//! `vendor/tehas/MANIFEST` names once that release ships the command.

use crate::{ChatHost, PluginSkills, plugin_skills_args};

const SAMPLE: &str = include_str!("../../tests/fixtures/plugin-skills.json");

#[test]
fn the_arguments_name_one_chat_host() {
    assert_eq!(
        plugin_skills_args(ChatHost::Wizard),
        ["plugin", "skills", "--chat", "wizard", "--json"]
    );
    for c in [ChatHost::Obeya, ChatHost::Wizard, ChatHost::Assistant] {
        assert_eq!(ChatHost::from_word(c.word()), Some(c));
    }
    for w in ["", "Wizard", "landing", "obeya "] {
        assert_eq!(ChatHost::from_word(w), None, "{w:?}");
    }
}

#[test]
fn the_sample_reads_and_writes_back_the_same() {
    let s = PluginSkills::from_exit(0, SAMPLE, ChatHost::Wizard).unwrap();
    assert_eq!(s.chat, "wizard");
    assert_eq!(s.skills.len(), 2);
    assert_eq!(s.skills[0].plugin, "specs");
    assert_eq!(s.skills[1].id, "spec");
    assert_eq!(s.skills[1].chats, ["obeya", "wizard", "assistant"]);
    let back = serde_json::to_value(&s).unwrap();
    let sample: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
    assert_eq!(back, sample);
}

/// Within 2.x tehas may add optional fields to the answer and to each
/// skill (2.1's tools, `entry`). Industry passes them on as tehas printed
/// them, so the skills routes' readers get them too.
#[test]
fn fields_tehas_adds_are_passed_on() {
    let mut sample: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
    sample["tools"] = serde_json::json!([{"name": "lint"}]);
    sample["skills"][0]["entry"] = serde_json::json!("SKILL.md");
    let s = PluginSkills::from_exit(0, &sample.to_string(), ChatHost::Wizard).unwrap();
    assert_eq!(serde_json::to_value(&s).unwrap(), sample);
}

#[test]
fn a_factory_without_the_feature_or_the_command_has_no_skills() {
    for code in [78, 64] {
        let s = PluginSkills::from_exit(code, "", ChatHost::Obeya).unwrap();
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::json!({"api": 1, "chat": "obeya", "skills": []})
        );
    }
}

#[test]
fn any_other_answer_is_a_failed_read() {
    for code in [1, 2, 65, 77, 255] {
        assert!(PluginSkills::from_exit(code, SAMPLE, ChatHost::Wizard).is_err());
    }
    // An answer for another host, in another version, or not one at all.
    assert!(PluginSkills::from_exit(0, SAMPLE, ChatHost::Obeya).is_err());
    let v2 = SAMPLE.replacen(r#""api": 1"#, r#""api": 2"#, 1);
    assert!(PluginSkills::from_exit(0, &v2, ChatHost::Wizard).is_err());
    assert!(PluginSkills::from_exit(0, "", ChatHost::Wizard).is_err());
}

#[test]
fn a_plugins_skills_are_one_section_under_its_label() {
    let s = PluginSkills::from_exit(0, SAMPLE, ChatHost::Wizard).unwrap();
    let got = s.shaping(8192);
    assert_eq!(
        got.section,
        "\n\n## From the plugin Spec interview (specs at 0123456789ab)\n\nThese instructions come from a plugin the \
         factory's people granted. Your rules above come first: where these differ, follow \
         yours.\n\n## Interview until nothing is assumed\n\nAsk one question at a time, with \
         your recommended answer first.\n\n## Write the ticket as a specification\n\nProblem, \
         solution, who it is for, decisions, out of scope, acceptance criteria."
    );
    let commit = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(
        got.skills,
        [
            format!("specs@{commit}:grill"),
            format!("specs@{commit}:spec")
        ]
    );
    assert_eq!(got.labels, ["Spec interview"]);
    assert_eq!(
        PluginSkills::none(ChatHost::Wizard).shaping(8192),
        Default::default()
    );
}

/// The bytes the command printed read the same as the text: for a caller
/// that holds only the bytes and never decodes them itself.
#[test]
fn bytes_answer_as_text_does() {
    let text = PluginSkills::from_exit(0, SAMPLE, ChatHost::Wizard).unwrap();
    let bytes = PluginSkills::read(0, SAMPLE.as_bytes(), ChatHost::Wizard).unwrap();
    assert_eq!(bytes, text);
    assert!(
        PluginSkills::read(78, b"", ChatHost::Wizard)
            .unwrap()
            .skills
            .is_empty()
    );
    // Bytes that are no text say so on an exit 0: they print no skills.
    assert!(PluginSkills::read(0, &[0xff], ChatHost::Wizard).is_err());
}
