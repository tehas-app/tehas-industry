//! The upstream lines the push writes ([`provision::create::upstream_push`])
//! are gated by the `adapter-upstream` word alone (#1773), as the plugin
//! lines are by theirs. The install, the upgrade and the config check hold
//! the push to the vendored kit's words ([`factory_api::kit_words`]), which
//! have listed the word since v2.1.0-beta.3: with them it writes the pair
//! `adapter_upstream` makes for a release at or past the kit's tag, none
//! for an older one, or stops with why there is none to give, whatever the
//! release. It never gives half the pair. The fixture of the kit's words
//! with the word taken out, as the vendored kit's were before v2.1.0-beta.3,
//! keeps the closed path tested: with them it writes nothing and the
//! factory keeps the App key path.

use factory_api::{ADAPTER_UPSTREAM, kit_words};

/// The example tree's settings with `gateway`.
fn with_gateway(gateway: Option<settings::Gateway>) -> settings::Settings {
    let mut s = crate::common::loaded();
    s.gateway = gateway;
    s
}

/// A gateway with the adapter listener on `listen`, named `name`, with two
/// pins; no adapter listener when `listen` is None.
fn gateway(listen: Option<&str>, name: Option<&str>) -> settings::Gateway {
    settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: None,
        servers: Default::default(),
        models: r#"{"providers":{}}"#.to_owned(),
        catalog: None,
        adapter_listen: listen.map(|l| l.parse().unwrap()),
        adapter_cert: None,
        adapter_cert_key: None,
        adapter_name: name.map(str::to_owned),
        adapter_cert_next: None,
        adapter_server_spki: vec![[0x11; 32], [0x22; 32]],
    }
}

fn open() -> Vec<&'static str> {
    let mut words = kit_words();
    words.push(ADAPTER_UPSTREAM);
    words
}

/// The vendored kit's words with the adapter upstream's word taken out:
/// the fixture of a kit that keeps the upstream closed, as the vendored
/// kit did before v2.1.0-beta.3.
fn closed() -> Vec<&'static str> {
    kit_words()
        .into_iter()
        .filter(|w| *w != ADAPTER_UPSTREAM)
        .collect()
}

/// A release past the vendored kit's (v2.1.0-beta.3).
const PAST_THE_KIT: &str = "v2.31.0";

fn push(s: &settings::Settings, words: &[&str]) -> Result<Option<[String; 2]>, String> {
    push_for(s, words, PAST_THE_KIT)
}

fn push_for(
    s: &settings::Settings,
    words: &[&str],
    release: &str,
) -> Result<Option<[String; 2]>, String> {
    let f = s.factories.values().next().unwrap();
    provision::create::upstream_push(s, f, words, release)
}

/// Every way the settings can stand: a named listener, and the three that
/// give no upstream.
fn every_gateway() -> [settings::Settings; 4] {
    [
        with_gateway(Some(gateway(
            Some("192.0.2.1:8481"),
            Some("gw.example.org"),
        ))),
        with_gateway(None),
        with_gateway(Some(gateway(None, None))),
        with_gateway(Some(gateway(Some("192.0.2.1:8481"), None))),
    ]
}

/// The fixture of a kit that keeps the upstream closed: whatever the
/// gateway, its words write no upstream line and stop on nothing.
#[test]
fn the_closed_kit_s_words_give_no_upstream_whatever_the_gateway() {
    let words = closed();
    assert!(!words.contains(&ADAPTER_UPSTREAM));
    for s in every_gateway() {
        assert_eq!(push(&s, &words), Ok(None));
    }
}

/// The vendored kit's own words open the upstream: a named listener gets
/// the pair for a release past the kit, and no upstream to give stops the
/// push with why. The guard keeps the closed fixture above meaningful: it
/// fails when the kit stops listing the word.
#[test]
fn the_vendored_kit_s_own_words_open_the_upstream() {
    assert!(kit_words().contains(&ADAPTER_UPSTREAM));
    let [named, none, ..] = every_gateway();
    let want = settings::view::adapter_upstream(&named).unwrap();
    assert_eq!(push(&named, &kit_words()), Ok(Some(want)));
    assert!(push(&none, &kit_words()).is_err());
}

/// With the word, a named listener gives the pair as the settings make it.
#[test]
fn with_the_word_a_named_listener_gives_the_pair() {
    let [named, ..] = every_gateway();
    let want = settings::view::adapter_upstream(&named).unwrap();
    assert_eq!(
        want,
        [
            "TEHAS_ADAPTER_UPSTREAM=https://gw.example.org:8481".to_owned(),
            format!(
                "TEHAS_ADAPTER_UPSTREAM_SPKI={} {}",
                "11".repeat(32),
                "22".repeat(32)
            ),
        ]
    );
    assert_eq!(push(&named, &open()), Ok(Some(want)));
}

/// With the word and no upstream to give, the push stops with the
/// settings' reason, the factory named: no half pair and no fall back to
/// the App key path. Each of the three causes.
#[test]
fn with_the_word_and_no_upstream_the_push_stops_with_why() {
    let [_, none, no_listener, no_name] = every_gateway();
    for s in [none, no_listener, no_name] {
        let why = settings::view::adapter_upstream(&s).unwrap_err();
        let name = &s.factories.values().next().unwrap().name;
        assert_eq!(push(&s, &open()), Err(format!("{name}: {why}")));
    }
}

/// With the word, the pair goes only to a release at or past the vendored
/// kit's tag, its own prereleases ordered before it: an older release
/// would stop on it, and keeps the App key path. A tag that is no release
/// opens nothing. Without an upstream to give, the push stops whatever the
/// release.
#[test]
fn with_the_word_the_pair_goes_only_to_a_release_at_or_past_the_kit() {
    let [named, none, ..] = every_gateway();
    let pair = settings::view::adapter_upstream(&named).unwrap();
    for release in [
        "v2.1.0-beta.3",
        "v2.1.0-rc.1",
        "v2.1.0",
        "v2.31.0",
        "v3.0.0",
    ] {
        assert_eq!(
            push_for(&named, &open(), release),
            Ok(Some(pair.clone())),
            "{release}"
        );
    }
    for release in [
        "v2.0.0-rc.1",
        "v2.0.0",
        "v2.0.9",
        "v2.1.0-alpha.3",
        "v2.1.0-beta.1",
        "v2.1.0-beta.2",
        "main",
        "",
    ] {
        assert_eq!(push_for(&named, &open(), release), Ok(None), "{release}");
        assert!(push_for(&none, &open(), release).is_err(), "{release}");
        assert_eq!(push_for(&named, &closed(), release), Ok(None));
    }
}
