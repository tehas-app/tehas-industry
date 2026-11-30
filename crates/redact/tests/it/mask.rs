//! `mask` keeps every rule of the workshop's mask before it (workshop-sessions'
//! scrub module, gone since G10 slice S2): these are its cases.

use redact::mask;

#[test]
fn named_secrets_are_hidden() {
    for (line, shown) in [
        ("GITHUB_TOKEN=abc123", "GITHUB_TOKEN=[hidden]"),
        ("export API_KEY='a b c'", "export API_KEY='[hidden]'"),
        (
            r#"{"password": "hunter2", "user": "j"}"#,
            r#"{"password": "[hidden]", "user": "j"}"#,
        ),
        ("client_secret: s3cr3t", "client_secret: [hidden]"),
        ("apiKey=xyz&page=2", "apiKey=[hidden]&page=2"),
        ("key=value", "key=[hidden]"),
        ("--token abc --verbose", "--token [hidden] --verbose"),
        ("--password=abc", "--password=[hidden]"),
        (r#"{\"token\":\"t0k\"}"#, r#"{\"token\":\"[hidden]\"}"#),
    ] {
        assert_eq!(mask(line), shown, "{line}");
    }
}

#[test]
fn names_that_are_not_secrets_stay() {
    for line in [
        "max_tokens: 4096",
        "input_tokens=9000",
        "token_count: 12",
        "monkey: banana",
        "keyboard=us",
        "see https://example.org/a:b",
        "crate::key::Thing",
        "--token-file /run/f",
        "test result: ok. 12 passed",
        "a basic test",
    ] {
        assert_eq!(mask(line), line, "{line}");
    }
}

#[test]
fn headers_and_bearers_are_hidden() {
    assert_eq!(
        mask("Authorization: Bearer abc.def"),
        "Authorization: [hidden]"
    );
    assert_eq!(
        mask(r#"curl -H "authorization: token xyz" url"#),
        r#"curl -H "authorization: [hidden]" url"#
    );
    assert_eq!(
        mask("sent Bearer abc.def.ghi ok"),
        "sent Bearer [hidden] ok"
    );
    assert_eq!(mask("the bearer of news"), "the bearer of news");
    assert_eq!(
        mask("git clone https://x-access-token:abc@github.com/a/b"),
        "git clone https://x-access-token:[hidden]@github.com/a/b"
    );
}

#[test]
fn known_token_shapes_are_hidden() {
    let ghp = format!("ghp_{}", "a".repeat(36));
    let pat = format!("github_pat_{}", "B1_".repeat(20));
    let sk = format!("sk-{}", "x".repeat(40));
    assert_eq!(mask(&format!("pushed with {ghp}")), "pushed with [hidden]");
    assert_eq!(mask(&format!("({pat})")), "([hidden])");
    assert_eq!(mask(&format!("model key {sk}.")), "model key [hidden].");
    assert_eq!(
        mask("risk-free sk-short task-runner"),
        "risk-free sk-short task-runner"
    );
}

#[test]
fn lines_are_masked_alone_and_kept_in_order() {
    assert_eq!(
        mask("a\nTOKEN=x\n\nb TOKEN=y\n"),
        "a\nTOKEN=[hidden]\n\nb TOKEN=[hidden]\n"
    );
}
