//! The gate client against a shell standing in for the gate.

use gate_client::Gate;
use testing::TestDir;

const BUSY: &str = include_str!("../../../vendor/tehas/api/status.busy.json");

fn gate_running(script: &str) -> Gate {
    Gate {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.to_owned(), "sh".into()],
    }
}

#[test]
fn a_command_line_splits_into_the_program_and_its_words() {
    let g = Gate::command("ssh -i key  gate").unwrap();
    assert_eq!(g.program.to_str(), Some("ssh"));
    assert_eq!(g.args, ["-i", "key", "gate"]);
    assert!(Gate::command("  ").is_none());
}

#[tokio::test(flavor = "current_thread")]
async fn a_failing_factory_s_status_is_still_an_answer() {
    let dir = TestDir::new("gate-client-status");
    let file = dir.path().join("status.json");
    std::fs::write(&file, BUSY).unwrap();
    // The shell checks the request is the whole form the gate matches.
    let script = format!(
        r#"[ "$*" = "factory status tehas" ] || exit 77; cat '{}'; exit 3"#,
        file.display()
    );
    let s = gate_client::factory_status(&gate_running(&script), "tehas").await;
    assert!(s.is_ok(), "{s:?}");
    // 1 is tehas 1.x's failed command, not the answer no, whatever it printed.
    let failed =
        gate_client::factory_status(&gate_running(&script.replace("exit 3", "exit 1")), "tehas")
            .await
            .unwrap_err();
    assert_eq!(failed, "the gate's factory status tehas exited 1");
    let other = gate_client::factory_status(&gate_running("exit 2"), "tehas")
        .await
        .unwrap_err();
    assert_eq!(other, "the gate's factory status tehas exited 2");
}

#[tokio::test(flavor = "current_thread")]
async fn plugin_skills_reads_the_gate_s_answer_for_its_chat_host() {
    use factory_api::ChatHost;
    let script = r#"[ "$*" = "factory plugin-skills tehas --chat wizard" ] || exit 77; echo '{"api":1,"chat":"wizard","skills":[]}'"#;
    let s = gate_client::plugin_skills(&gate_running(script), "tehas", ChatHost::Wizard)
        .await
        .unwrap();
    assert!(s.skills.is_empty());
    // The gate settles the factory's 78 and 64; its own are failures.
    for code in [1, 64, 77, 78] {
        let r = gate_client::plugin_skills(
            &gate_running(&format!("exit {code}")),
            "tehas",
            ChatHost::Wizard,
        )
        .await;
        assert!(r.is_err(), "{code}: {r:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_answer_goes_as_the_gate_s_words_and_reads_its_outcome() {
    use factory_api::factory::{AnswerAsk, AnswerOutcome, Choice};
    use gate_client::AnswerFault;
    let script = r#"[ "$*" = "factory answer tehas 12 option:2 --by alice" ] || exit 77; echo '{"outcome":"recorded","replaced":true}'"#;
    let ask = AnswerAsk::new(12, Choice::Option(2), "alice").unwrap();
    assert_eq!(
        gate_client::factory_answer(&gate_running(script), "tehas", &ask).await,
        Ok(AnswerOutcome::Recorded { replaced: true })
    );
    let nothing = gate_running(r#"echo '{"outcome":"nothing-waits"}'"#);
    assert_eq!(
        gate_client::factory_answer(&nothing, "tehas", &ask).await,
        Ok(AnswerOutcome::NothingWaits)
    );
    // An outcome it does not know, and every failure of the gate, recorded
    // nothing that reads.
    for script in [
        r#"echo '{"outcome":"later"}'"#.to_owned(),
        r#"echo '{"outcome":"recorded"}'"#.to_owned(),
        "exit 1".to_owned(),
        "exit 64".to_owned(),
        "exit 77".to_owned(),
        "exit 78".to_owned(),
    ] {
        let r = gate_client::factory_answer(&gate_running(&script), "tehas", &ask).await;
        assert!(matches!(r, Err(AnswerFault::Failed(_))), "{script}: {r:?}");
    }
}

/// Words go on the gate's standard input, and the request names only
/// `--text -`.
#[tokio::test(flavor = "current_thread")]
async fn an_answer_in_words_goes_on_the_gate_s_standard_input() {
    use factory_api::factory::{AnswerAsk, AnswerOutcome, Choice};
    let script = r#"[ "$*" = "factory answer tehas 12 --text - --by alice" ] || exit 77; [ "$(cat)" = "Yes, both." ] || exit 76; echo '{"outcome":"recorded","replaced":false}'"#;
    let ask = AnswerAsk::new(12, Choice::Text("Yes, both.".to_owned()), "alice").unwrap();
    assert_eq!(
        gate_client::factory_answer(&gate_running(script), "tehas", &ask).await,
        Ok(AnswerOutcome::Recorded { replaced: false })
    );
}

/// The question goes as the gate's words and reads its outcome; an outcome
/// it does not know, a choice that is not a word, and every failure of the
/// gate are errors.
#[tokio::test(flavor = "current_thread")]
async fn a_question_goes_as_the_gate_s_words_and_reads_its_outcome() {
    use factory_api::factory::{Choice, QuestionOutcome};
    let waits = r#"{"outcome":"waits","question":{"issue":12,"id":4001,"kind":"park","asked_at":"2026-10-17T14:00:20Z","choices":[{"label":"Leave it parked","choice":"park"}]}}"#;
    let script = format!(r#"[ "$*" = "factory question tehas 12" ] || exit 77; echo '{waits}'"#);
    let Ok(QuestionOutcome::Waits { question }) =
        gate_client::factory_question(&gate_running(&script), "tehas", 12).await
    else {
        panic!("the question reads");
    };
    assert_eq!(*question.choices()[0].choice(), Choice::Park);
    let nothing = gate_running(r#"echo '{"outcome":"nothing-waits"}'"#);
    assert_eq!(
        gate_client::factory_question(&nothing, "tehas", 12).await,
        Ok(QuestionOutcome::NothingWaits)
    );
    let ticked = waits.replace(r#""choice":"park""#, r#""choice":"Leave it parked""#);
    for script in [
        r#"echo '{"outcome":"later"}'"#.to_owned(),
        format!("echo '{ticked}'"),
        "exit 1".to_owned(),
        "exit 77".to_owned(),
    ] {
        let r = gate_client::factory_question(&gate_running(&script), "tehas", 12).await;
        assert!(r.is_err(), "{script}: {r:?}");
    }
    assert!(
        gate_client::factory_question(&gate_running("exit 0"), "tehas", 0)
            .await
            .is_err()
    );
}
