use std::path::Path;

use workshop_sessions::feed::{Reading, pass_prompt, reading};

const PASS: &str = "Run one millwright pass.";

fn env() -> &'static Path {
    Path::new("/settings/factories/tehas/instance.env")
}

#[test]
fn the_feed_is_on_only_at_exactly_one() {
    for (text, on) in [
        ("TEHAS_REPO=acme/acme-web\nTEHAS_MILLWRIGHT_FEED=1\n", true),
        ("TEHAS_MILLWRIGHT_FEED=\"1\"\n", true),
        ("TEHAS_MILLWRIGHT_FEED=0\n", false),
        ("TEHAS_MILLWRIGHT_FEED=\n", false),
        ("TEHAS_MILLWRIGHT_FEED=yes\n", false),
        ("# TEHAS_MILLWRIGHT_FEED=1\n", false),
        ("TEHAS_MILLWRIGHT_FEED=1\nTEHAS_MILLWRIGHT_FEED=0\n", false),
    ] {
        assert_eq!(reading(env(), Ok(text)).on, on, "{text:?}");
    }
}

#[test]
fn a_reading_names_its_source() {
    assert_eq!(
        reading(env(), Ok("TEHAS_MILLWRIGHT_FEED=1\n")).from,
        "TEHAS_MILLWRIGHT_FEED=\"1\" in /settings/factories/tehas/instance.env"
    );
    assert_eq!(
        reading(env(), Ok("TEHAS_REPO=acme/acme-web\n")).from,
        "TEHAS_MILLWRIGHT_FEED unset in /settings/factories/tehas/instance.env"
    );
    let unread = reading(env(), Err("No such file or directory"));
    assert!(!unread.on);
    assert_eq!(
        unread.from,
        "/settings/factories/tehas/instance.env does not read: No such file or directory"
    );
}

#[test]
fn a_file_that_does_not_read_is_off() {
    let gone = workshop_sessions::feed::read(Path::new("/nonexistent/instance.env"));
    assert!(!gone.on);
    assert!(gone.from.contains("does not read"), "{}", gone.from);
}

#[test]
fn the_pass_prompt_begins_with_the_pass_and_states_the_feed() {
    let on = reading(env(), Ok("TEHAS_MILLWRIGHT_FEED=1\n"));
    let p = pass_prompt(PASS, &on, Some("1"));
    assert!(p.starts_with(PASS), "{p}");
    assert!(
        p.contains(
            "Feed: on (MW_FEED=1), from TEHAS_MILLWRIGHT_FEED=\"1\" in /settings/factories/tehas/instance.env"
        ),
        "{p}"
    );
    assert!(p.contains("`feed: on, from`"), "{p}");
    assert!(
        p.contains("your reply in the chat does not carry it"),
        "{p}"
    );
    assert!(p.contains("name it as stale"), "{p}");
    assert!(!p.contains("in your environment"), "{p}");
}

#[test]
fn a_stale_rule_copy_does_not_turn_the_feed_off() {
    // The case of #408: the settings say on, and an older copy said off.
    let on = reading(env(), Ok("TEHAS_MILLWRIGHT_FEED=1\n"));
    let p = pass_prompt(PASS, &on, Some("0"));
    assert!(p.contains("Feed: on (MW_FEED=1)"), "{p}");
    assert!(
        p.contains("MW_FEED=0 in your environment is from when this session started"),
        "{p}"
    );
    assert!(p.contains("act on MW_FEED=1"), "{p}");
}

#[test]
fn an_unknown_start_value_is_not_named() {
    let off = Reading {
        on: false,
        from: "x".into(),
    };
    let p = pass_prompt(PASS, &off, None);
    assert!(p.contains("Feed: off (MW_FEED=0), from x"), "{p}");
    assert!(!p.contains("in your environment"), "{p}");
}
