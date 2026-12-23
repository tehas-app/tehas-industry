//! The gate client against a shell standing in for the gate.

use gate_client::Gate;
use testing::TestDir;

const BUSY: &str = include_str!("../../../../vendor/tehas/api/status.busy.json");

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
    let waits = r#"{"outcome":"waits","question":{"issue":12,"id":4001,"kind":"park","askedAt":"2026-10-17T14:00:20Z","choices":[{"label":"Leave it parked","choice":"park"}]}}"#;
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
    let label = waits.replace(r#""choice":"park""#, r#""choice":"Leave it parked""#);
    for script in [
        r#"echo '{"outcome":"later"}'"#.to_owned(),
        format!("echo '{label}'"),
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

/// Industry's status is asked for as `status --json`. JSON that is not a
/// status, a refused request and a body that is not JSON are failed reads,
/// not an empty page.
#[tokio::test(flavor = "current_thread")]
async fn industry_s_status_is_asked_for_as_json() {
    let gate = gate_running(
        r#"[ "$*" = "status --json" ] || exit 77; echo '{"api":2,"at":1793280000,"pools":[]}'"#,
    );
    let v = gate_client::industry_status(&gate).await.unwrap();
    assert_eq!(v.at, 1_793_280_000);
    for script in [
        r#"echo '{"asked":"status --json"}'"#,
        "exit 77",
        "echo hello",
    ] {
        let got = gate_client::industry_status(&gate_running(script)).await;
        assert!(got.is_err(), "{script}");
    }
    // A body that is not JSON says which of the gate's answers it was, and
    // none of the body.
    let why = gate_client::industry_status(&gate_running("echo hello"))
        .await
        .unwrap_err();
    assert_eq!(why, "the gate's status --json is not JSON");
}

/// The least answer `usage --json` gives: nothing read yet.
const USAGE: &str = r#"{"at":"2026-11-01T12:00:07Z","behind_bytes":0,"last_5m":[],"hours":[],"days":[],"unreadable":0}"#;

/// A factory's token use is asked for by its name, as three arguments and
/// nothing after them: the gate splits the request on single spaces and
/// matches it whole, so `usage --json acme-web --json` is refused with 77
/// (tehas-industry#450). JSON that is not an answer, and a gate that does not
/// know the form, as an older gate, are failed reads, and which of the two
/// it was is told.
#[tokio::test(flavor = "current_thread")]
async fn a_factory_s_usage_is_asked_for_of_that_factory() {
    let gate = gate_running(&format!(
        r#"[ $# = 3 ] && [ "$1" = usage ] && [ "$2" = --json ] && [ "$3" = acme-web ] || exit 77; echo '{USAGE}'"#
    ));
    let v = gate_client::industry_usage(&gate, "acme-web")
        .await
        .unwrap();
    assert_eq!(v.at, "2026-11-01T12:00:07Z");
    for (script, no_answer) in [
        (r#"echo '{"n":3}'"#, false),
        ("echo no JSON at all", false),
        ("exit 77", true),
        ("kill $", true),
        ("echo", true),
    ] {
        let got = gate_client::industry_usage(&gate_running(script), "acme-web").await;
        let nothing = match got.unwrap_err() {
            gate_client::UsageFault::NoAnswer(_) => true,
            gate_client::UsageFault::Unreadable(_) => false,
        };
        assert_eq!(nothing, no_answer, "{script}");
    }
}

/// A number outside the range tehas would refuse is answered before the gate
/// is asked: the guard answers, and a gate that would fail any command is
/// never run.
#[tokio::test(flavor = "current_thread")]
async fn an_issue_number_outside_the_range_is_refused_without_running_the_gate() {
    for n in [0, 1_000_000_000_u64] {
        let err = gate_client::factory_history_issue(&gate_running("exit 77"), "acme-web", n)
            .await
            .unwrap_err();
        assert_eq!(err, format!("#{n} is not an issue number"));
    }
}
