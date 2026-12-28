//! `tehas start <issue>`: the arguments industry builds, what its answer and
//! its exit statuses mean. `tests/fixtures/start-usage.txt` is the command's usage
//! text at tehas v0.30.2 (console/src/usage/start.txt at commit ce0bfc34).
//! The vendored release predates it, so it is copied here; copy it again
//! from the tag `vendor/tehas/MANIFEST` names when that moves past v0.30.2.

use crate::{Api, HOST_START, NEEDED, OPTIONAL, Start, StartAsk, start_args};

const USAGE: &str = include_str!("../../tests/fixtures/start-usage.txt");

/// Every millwright start is the factory's own `tehas start`, so a factory
/// without the feature is not one industry manages: no label stands in.
#[test]
fn the_feature_is_needed() {
    assert_eq!(HOST_START, "host-start");
    assert!(NEEDED.contains(&HOST_START));
    assert!(!OPTIONAL.contains(&HOST_START));
    let with = Api::parse(
        &serde_json::json!({"api": 1, "repo": "acme/web", "features": NEEDED}).to_string(),
    )
    .unwrap();
    assert!(with.check_manageable().is_ok());
    let rest: Vec<&str> = NEEDED.into_iter().filter(|f| *f != HOST_START).collect();
    let without = Api::parse(
        &serde_json::json!({"api": 1, "repo": "acme/web", "features": rest}).to_string(),
    )
    .unwrap();
    let e = without.check_manageable().unwrap_err().to_string();
    assert_eq!(e, "the factory lacks \"host-start\"");
}

#[test]
fn the_arguments_approve_one_issue() {
    assert_eq!(start_args(12).unwrap(), ["start", "12", "--json"]);
    assert!(USAGE.contains("tehas start <issue>"));
    assert!(USAGE.contains("tehas start ... --json"));
    assert_eq!(start_args(0), None);
    assert_eq!(start_args(crate::ISSUE_MAX + 1), None);
    assert!(start_args(crate::ISSUE_MAX).is_some());
    // Never --clear: industry takes no approval back.
    for n in [1, 12, crate::ISSUE_MAX] {
        assert!(!start_args(n).unwrap().iter().any(|a| a == "--clear"));
    }
}

#[test]
fn the_answer_reads() {
    let shown = USAGE
        .split("With --json, ")
        .nth(1)
        .and_then(|t| t.split("\n--clear").next())
        .unwrap();
    assert!(shown.contains(r#""by": "host""#), "{shown}");
    let answer = r#"{"api": 1, "issue": 12, "approval": {"at": "2026-10-17T14:05:00Z", "by": "host", "how": "host", "body_sha256": "ab", "title_sha256": "cd"}, "cleared": false}"#;
    let s = Start::parse(answer).unwrap();
    assert!(s.approved(12));
    assert!(!s.approved(13));

    let none =
        Start::parse(r#"{"api": 1, "issue": 12, "approval": null, "cleared": false}"#).unwrap();
    assert!(!none.approved(12));
    let cleared = answer.replace(r#""cleared": false"#, r#""cleared": true"#);
    assert!(!Start::parse(&cleared).unwrap().approved(12));
    let other = answer.replace(r#""how": "host""#, r#""how": "label""#);
    assert!(!Start::parse(&other).unwrap().approved(12));
    assert!(Start::parse(&answer.replace(r#""api": 1"#, r#""api": 2"#)).is_err());
}

/// The exit statuses the usage text names, each with what it means.
#[test]
fn each_exit_the_usage_names_reads() {
    let exit = USAGE.split("Exit:").nth(1).unwrap();
    let words: String = exit.split_whitespace().collect::<Vec<_>>().join(" ");
    for says in [
        "0 approved",
        "1 GitHub has no open issue of that number or did not answer",
        "64 a bad argument, which writes nothing",
        "78 the instance settings are missing or malformed",
    ] {
        assert!(words.contains(says), "{says}");
    }
    assert_eq!(StartAsk::from_exit(0, ""), StartAsk::Approved);
    assert_eq!(
        StartAsk::from_exit(1, " no open issue #12 \n"),
        StartAsk::Refused("no open issue #12".to_owned())
    );
    assert_eq!(StartAsk::from_exit(64, "x"), StartAsk::Broken(64));
    assert_eq!(StartAsk::from_exit(78, "x"), StartAsk::Broken(78));
    assert_eq!(StartAsk::from_exit(2, ""), StartAsk::Broken(2));
}

/// What `tehas start <issue> --json` gave back, read whole: nothing is a
/// start until the exit approves, the answer reads and it records the
/// host's approval of the issue asked for; every other case is the words
/// that say why nothing was recorded, naming the command. millwright's
/// start calls this instead of decoding and parsing the answer by hand.
#[test]
fn a_start_is_recorded_only_by_an_answer_that_records_it() {
    use crate::factory::Output;
    let out = |status: Option<i32>, stdout: &[u8], stderr: &str| Output {
        status,
        stdout: stdout.to_vec(),
        stderr: stderr.to_owned(),
        stderr_bytes: 0,
    };
    let approved: &[u8] = br#"{"api": 1, "issue": 7, "approval": {"at": "2026-11-14T10:00:00Z", "by": "host", "how": "host", "body_sha256": "a", "title_sha256": "b"}, "cleared": false}"#;
    assert_eq!(
        StartAsk::recorded(7, Ok(out(Some(0), approved, ""))),
        Ok(())
    );
    // An approval of another issue is not the start asked for.
    assert_eq!(
        StartAsk::recorded(8, Ok(out(Some(0), approved, ""))).unwrap_err(),
        "tehas start 8: its answer records no host approval of #8"
    );
    assert_eq!(
        StartAsk::recorded(7, Ok(out(Some(1), b"", "#7 is closed"))).unwrap_err(),
        "tehas start 7: refused: it said \"#7 is closed\""
    );
    assert_eq!(
        StartAsk::recorded(7, Ok(out(Some(78), b"", "TEHAS_REPO unset"))).unwrap_err(),
        "tehas start 7: exit 78: it said \"TEHAS_REPO unset\""
    );
    assert!(
        StartAsk::recorded(7, Ok(out(Some(0), b"approved #7", "")))
            .unwrap_err()
            .starts_with("tehas start 7: "),
        "an answer that does not read is said as the start's"
    );
    let bytes = [0xff];
    assert_eq!(
        StartAsk::recorded(7, Ok(out(Some(0), &bytes, ""))).unwrap_err(),
        "tehas start 7: its answer is not UTF-8"
    );
    // A command that did not run at all says so named.
    assert_eq!(
        StartAsk::recorded(7, Err(std::io::Error::other("incus: gone"))).unwrap_err(),
        "tehas start 7: incus: gone"
    );
}
