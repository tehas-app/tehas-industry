//! Host messages (tehas#1873, tehas#1875, tehas v0.29.0): the arguments of
//! `tehas host-message set` and `clear`, and `tehas host-message list --json`
//! as industry reads it. The list's shape is the vendored sample,
//! `vendor/tehas/api/host-messages.sample.json`; the rules of `set` are the
//! ones host/docs/api.md gives at v0.29.0, which ships no sample of them.

use factory_api::{
    HOST_MESSAGE, HOST_MESSAGE_HEALTH, HostMessage, HostMessageLevel, HostMessageSet, HostMessages,
    host_message_clear, host_message_link_ok, host_message_list, host_message_text,
};

const SAMPLE: &str = include_str!("../../../../vendor/tehas/api/host-messages.sample.json");

fn set(id: &str, text: &str, link: Option<&str>) -> HostMessageSet {
    HostMessageSet {
        id: id.to_owned(),
        level: HostMessageLevel::Warn,
        text: text.to_owned(),
        link: link.map(str::to_owned),
    }
}

/// tehas 1.0 folds `host-message-health` into `host-message` and names only
/// that; every release from `LOWEST` that names it shows the messages. So
/// only `host-message` is needed, and a factory that names only it is
/// managed.
#[test]
fn host_message_is_needed_and_its_health_word_is_not() {
    assert_eq!(HOST_MESSAGE, "host-message");
    assert_eq!(HOST_MESSAGE_HEALTH, "host-message-health");
    assert!(factory_api::NEEDED.contains(&HOST_MESSAGE));
    assert!(!factory_api::NEEDED.contains(&HOST_MESSAGE_HEALTH));
    assert!(!factory_api::OPTIONAL.contains(&HOST_MESSAGE));
    assert!(!factory_api::OPTIONAL.contains(&HOST_MESSAGE_HEALTH));
    let api = factory_api::Api::parse(
        &serde_json::json!({"api": 1, "repo": "acme/web", "features": factory_api::NEEDED})
            .to_string(),
    )
    .unwrap();
    assert!(api.check_manageable().is_ok());
}

#[test]
fn set_arguments() {
    assert_eq!(
        set(
            "industry-paused-1",
            "Takes no new work.",
            Some("https://web.example.org/")
        )
        .args()
        .unwrap(),
        [
            "host-message",
            "set",
            "industry-paused-1",
            "--level",
            "warn",
            "--text",
            "Takes no new work.",
            "--link",
            "https://web.example.org/"
        ]
    );
    let mut info = set("a", "x", None);
    info.level = HostMessageLevel::Info;
    assert_eq!(
        info.args().unwrap(),
        ["host-message", "set", "a", "--level", "info", "--text", "x"]
    );
    assert_eq!(HostMessageLevel::Alert.word(), "alert");
}

#[test]
fn set_refuses_what_tehas_would_refuse_or_change() {
    let long = "x".repeat(201);
    let refused = [
        set("", "x", None),
        set("Upper", "x", None),
        set(&"a".repeat(33), "x", None),
        set("a_b", "x", None),
        set("a", "", None),
        set("a", &long, None),
        set("a", "two\nlines", None),
        set("a", " padded", None),
        set("a", "x", Some("javascript:alert(1)")),
        set("a", "x", Some("https://user@example.org/")),
        set("a", "x", Some("https://example.org/a b")),
        set("a", "x", Some("https://")),
        set("a", "x", Some("https://example.org:x/")),
    ];
    for s in refused {
        assert!(s.args().is_none(), "{s:?}");
    }
    assert!(set("a", &"é".repeat(200), None).args().is_some());
}

#[test]
fn text_is_folded_as_tehas_folds_it() {
    assert_eq!(host_message_text(" a\nb\t").as_deref(), Some("a b"));
    assert_eq!(host_message_text("a\u{2028}b").as_deref(), Some("a b"));
    assert_eq!(host_message_text("\n\n"), None);
    assert_eq!(host_message_text(&"x".repeat(201)), None);
    assert_eq!(host_message_text(&"x".repeat(200)).unwrap().len(), 200);
}

#[test]
fn links_follow_tehas_rules() {
    for ok in [
        "https://github.com/acme/web/issues/9",
        "http://web.example.org:8080/x?y#z",
        "https://[::1]/",
    ] {
        assert!(host_message_link_ok(ok), "{ok}");
    }
    let long = format!("https://example.org/{}", "a".repeat(512));
    for bad in [
        "ftp://example.org/",
        "https://",
        "https:///path",
        "https://ex ample.org/",
        "https://exämple.org/",
        "https://a:b@example.org/",
        "https://example.org:/",
        long.as_str(),
    ] {
        assert!(!host_message_link_ok(bad), "{bad}");
    }
}

#[test]
fn clear_and_list_arguments() {
    assert_eq!(
        host_message_clear("industry-frozen-1").unwrap(),
        ["host-message", "clear", "industry-frozen-1"]
    );
    assert!(host_message_clear("No").is_none());
    assert_eq!(host_message_list(), ["host-message", "list", "--json"]);
}

#[test]
fn the_list_reads_as_the_docs_print_it() {
    let doc = r#"{"api": 1, "messages": [{"id": "disk-low", "level": "warn", "text": "Disk 91% full", "link": null, "at": "2026-11-12T18:03:00Z"}]}"#;
    let list = HostMessages::parse(doc).unwrap();
    assert_eq!(list.messages.len(), 1);
    let m = &list.messages[0];
    assert_eq!(m.id, "disk-low");
    assert_eq!(m.level, HostMessageLevel::Warn);
    assert_eq!(m.link, None);
    assert_eq!(m.at.to_rfc3339(), "2026-11-12T18:03:00+00:00");

    let empty = HostMessages::parse(r#"{"api":1,"messages":[]}"#).unwrap();
    assert!(empty.messages.is_empty());

    for bad in [
        r#"{"api":2,"messages":[]}"#,
        r#"{"api":1}"#,
        r#"{"api":1,"messages":[{"id":"a","level":"loud","text":"x","link":null,"at":"2026-11-12T18:03:00Z"}]}"#,
        r#"{"api":1,"messages":[{"id":"a","level":"info","text":"x","link":null,"at":"yesterday"}]}"#,
    ] {
        assert!(HostMessages::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_vendored_list_parses() {
    let list = HostMessages::parse(SAMPLE).unwrap();
    assert_eq!(list.messages.len(), 1);
    let m = &list.messages[0];
    assert_eq!(m.id, "disk-low");
    assert_eq!(m.level, HostMessageLevel::Warn);
    assert_eq!(m.text, "Disk 91% full");
    assert_eq!(m.link.as_deref(), Some("https://example.org/disks"));
    assert_eq!(m.at.to_rfc3339(), "2026-11-12T21:19:49+00:00");
    // What the sample shows, industry would set in the same words.
    let again = set(&m.id, &m.text, m.link.as_deref());
    assert!(again.args().is_some());
    assert!(again.shown_by(m));
}

#[test]
fn a_set_is_shown_by_a_message_that_says_the_same() {
    let s = set("a", "x", Some("https://example.org/"));
    let shown = |text: &str, link: Option<&str>| HostMessage {
        id: "a".to_owned(),
        level: HostMessageLevel::Warn,
        text: text.to_owned(),
        link: link.map(str::to_owned),
        at: "2026-11-12T18:03:00Z".parse().unwrap(),
    };
    assert!(s.shown_by(&shown("x", Some("https://example.org/"))));
    assert!(!s.shown_by(&shown("y", Some("https://example.org/"))));
    assert!(!s.shown_by(&shown("x", None)));
    let mut louder = shown("x", Some("https://example.org/"));
    louder.level = HostMessageLevel::Alert;
    assert!(!s.shown_by(&louder));
}
