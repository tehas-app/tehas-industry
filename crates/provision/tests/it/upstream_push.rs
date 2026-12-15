//! The upstream lines the push writes ([`provision::create::upstream_push`])
//! are gated by the `adapter-upstream` word alone (#1773), as the plugin
//! lines are by theirs. The install, the upgrade and the config check hold
//! the push to the vendored kit's words ([`factory_api::kit_words`]), which
//! have listed the word since the tag the kit's PIN names: with them it
//! writes what
//! `adapter_upstream` makes for a release at or past the kit's tag, none
//! for an older one, or stops with why there is none to give, whatever the
//! release. On the path it gives four lines, the pair and the paths of the
//! factory's client certificate and key on its machine (#2634), checked as
//! the settings check them: never some of the four, and never half the
//! pair. The fixture of the kit's words with the word taken out, as the
//! vendored kit's stood before the tag its PIN names, keeps the closed
//! path tested:
//! with them it writes nothing and the factory keeps the App key path.

use factory_api::{ADAPTER_UPSTREAM, kit_words};

use crate::common::ClientFiles;

/// The client files every test here gives the example's factories, made
/// once for the whole run.
fn client() -> &'static ClientFiles {
    static FILES: std::sync::OnceLock<ClientFiles> = std::sync::OnceLock::new();
    FILES.get_or_init(ClientFiles::new)
}

/// The example tree's settings with `gateway`, each factory given the
/// client files and their pin.
fn with_gateway(gateway: Option<settings::Gateway>) -> settings::Settings {
    let mut s = crate::common::loaded();
    s.gateway = gateway;
    s.factories.values_mut().for_each(|f| client().give(f));
    s
}

/// The example's factory login on its machine.
fn user(s: &settings::Settings) -> &str {
    let settings::Backend::Incus { user, .. } = &s.backend;
    user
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
/// kit's own words stood before the tag its PIN names.
fn closed() -> Vec<&'static str> {
    kit_words()
        .into_iter()
        .filter(|w| *w != ADAPTER_UPSTREAM)
        .collect()
}

/// The tag of the vendored kit, read from its PIN, so the laws here name
/// the release on the path by the kit itself and keep their meaning when
/// the kit moves.
fn kit_tag() -> &'static str {
    include_str!("../../../../vendor/tehas/PIN").trim()
}

/// A release past the vendored kit's tag.
const PAST_THE_KIT: &str = "v2.31.0";

/// The lines the push writes, when it writes any.
type Lines = Result<Option<[String; 4]>, String>;

fn push(s: &settings::Settings, words: &[&str]) -> Lines {
    push_for(s, words, PAST_THE_KIT)
}

fn push_for(s: &settings::Settings, words: &[&str], release: &str) -> Lines {
    let f = s.factories.values().next().unwrap();
    provision::create::upstream_push(s, f, words, release).map(|u| u.map(|u| u.lines))
}

/// The four lines the push writes for `s` with the word open, the pair as
/// the settings make it and the paths of the client's two files under
/// `/etc/tehas/upstream/<user>`.
fn four(s: &settings::Settings) -> [String; 4] {
    let ([upstream, pins], _) = settings::view::adapter_upstream(s, None).unwrap();
    let user = user(s);
    [
        upstream,
        pins,
        format!("TEHAS_ADAPTER_UPSTREAM_CERT=/etc/tehas/upstream/{user}/client.pem"),
        format!("TEHAS_ADAPTER_UPSTREAM_CERT_KEY=/etc/tehas/upstream/{user}/client.key"),
    ]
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
/// the four lines for a release past the kit, and no upstream to give stops
/// the push with why. The guard keeps the closed fixture above meaningful:
/// it fails when the kit stops listing the word.
#[test]
fn the_vendored_kit_s_own_words_open_the_upstream() {
    assert!(kit_words().contains(&ADAPTER_UPSTREAM));
    let [named, none, ..] = every_gateway();
    assert_eq!(push(&named, &kit_words()), Ok(Some(four(&named))));
    assert!(push(&none, &kit_words()).is_err());
}

/// With the word, a named listener gives the pair as the settings make it,
/// and the paths of the client's certificate and key on the machine, owned
/// by root under `/etc/tehas/upstream/<user>`.
#[test]
fn with_the_word_a_named_listener_gives_the_four_lines() {
    let [named, ..] = every_gateway();
    assert_eq!(user(&named), "tehas");
    let want = four(&named);
    assert_eq!(
        want,
        [
            "TEHAS_ADAPTER_UPSTREAM=https://gw.example.org:8481".to_owned(),
            format!(
                "TEHAS_ADAPTER_UPSTREAM_SPKI={} {}",
                "11".repeat(32),
                "22".repeat(32)
            ),
            "TEHAS_ADAPTER_UPSTREAM_CERT=/etc/tehas/upstream/tehas/client.pem".to_owned(),
            "TEHAS_ADAPTER_UPSTREAM_CERT_KEY=/etc/tehas/upstream/tehas/client.key".to_owned(),
        ]
    );
    assert_eq!(push(&named, &open()), Ok(Some(want)));
}

/// With the word, a factory on the path whose client the settings refuse
/// stops the push with the settings' reason, the factory named: none of the
/// four lines. One before the kit's release is not on the path, and its
/// client is not read.
#[test]
fn with_the_word_a_client_the_settings_refuse_stops_the_push() {
    let [mut named, ..] = every_gateway();
    let name = named.factories.keys().next().unwrap().clone();
    let f = named.factories.get_mut(&name).unwrap();
    f.adapter_client_key = None;
    let f = &named.factories[&name];
    let paths = [
        "/etc/tehas/upstream/tehas/client.pem",
        "/etc/tehas/upstream/tehas/client.key",
    ];
    let why = settings::view::adapter_upstream(&named, Some((f, paths))).unwrap_err();
    assert!(why.contains("adapter_client_key is not set"), "{why}");
    assert_eq!(push(&named, &open()), Err(format!("{name}: {why}")));
    assert_eq!(push_for(&named, &open(), "v2.0.0"), Ok(None));
    // With the word closed, as on the closed fixture (the vendored kit's
    // words before the tag its PIN names listed no upstream), the client
    // is not read at all and nothing goes.
    assert_eq!(push(&named, &closed()), Ok(None));
}

/// The paths on the machine hold the backend's user, so a user the
/// factory's path rule refuses stops the push before anything, naming the
/// line it would be: never a path the factory refuses.
#[test]
fn a_user_whose_paths_the_factory_refuses_stops_the_push() {
    for bad in ["te..ham", "a b", "a/../b", ""] {
        let [mut named, ..] = every_gateway();
        let settings::Backend::Incus { user, .. } = &mut named.backend;
        *user = bad.to_owned();
        let name = named.factories.keys().next().unwrap().clone();
        let r = push(&named, &open());
        let at = format!("/etc/tehas/upstream/{bad}/client.pem");
        assert_eq!(
            r,
            Err(format!(
                "{name}: TEHAS_ADAPTER_UPSTREAM_CERT would be {at:?} on the factory's machine, a path the factory refuses: the backend user names it"
            )),
            "{bad:?}"
        );
    }
}

/// With the word and no upstream to give, the push stops with the
/// settings' reason, the factory named: no half pair and no fall back to
/// the App key path. Each of the three causes.
#[test]
fn with_the_word_and_no_upstream_the_push_stops_with_why() {
    let [_, none, no_listener, no_name] = every_gateway();
    for s in [none, no_listener, no_name] {
        let why = settings::view::adapter_upstream(&s, None).unwrap_err();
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
    let lines = four(&named);
    for release in [kit_tag(), "v2.1.0", "v2.31.0", "v3.0.0"] {
        assert_eq!(
            push_for(&named, &open(), release),
            Ok(Some(lines.clone())),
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
        "v2.1.0-rc.1",
        "main",
        "",
    ] {
        assert_eq!(push_for(&named, &open(), release), Ok(None), "{release}");
        assert!(push_for(&none, &open(), release).is_err(), "{release}");
        assert_eq!(push_for(&named, &closed(), release), Ok(None));
    }
}

/// The kit's tag minus one of its last dotted number, read from the PIN:
/// the prerelease one before the kit's own tag. `beta.3` answers with
/// `beta.2`. A tag whose number is `0`, a final tag and a kit pinned by a
/// commit have no prerelease one before to name: the answer is then a tag
/// that is no release, which opens nothing either.
fn one_before_the_kit() -> String {
    let kit = kit_tag();
    match kit.rsplit_once('.') {
        Some((base, n))
            if base.contains('-') && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) =>
        {
            let below = n.parse::<u32>().unwrap_or_default().saturating_sub(1);
            format!("{base}.{below}")
        }
        _ => format!("{kit}-below"),
    }
}

/// The floor's lower edge, built from the PIN rather than named: the
/// prerelease one before the kit's own tag is a release below the floor,
/// so it gets no upstream, and a push with nothing to give still stops
/// with why. Built from the PIN, it keeps the edge when the kit moves
/// (tehas-app/tehas-industry#2734).
#[test]
fn the_prerelease_one_before_the_kit_s_tag_gives_no_upstream() {
    let [named, none, ..] = every_gateway();
    let release = one_before_the_kit();
    assert_eq!(push_for(&named, &open(), &release), Ok(None), "{release}");
    assert!(
        push_for(&none, &open(), &release).is_err(),
        "{release}: a push with nothing to give stops whatever the release"
    );
    assert_eq!(push_for(&named, &closed(), &release), Ok(None), "{release}");
}

/// The example as shipped asks for nothing: its `factory.toml` names
/// neither half of the client pair and `industry.toml` names no listener,
/// so the push gives no upstream for a create's tag and for an upgrade's
/// at a release at or past the kit's, and the factory keeps the App key
/// path (tehas-app/tehas-industry#2834). The shipped text is asked, not
/// the copy with the listener that the rest of this file builds.
#[test]
fn the_example_as_shipped_gives_no_upstream_for_a_create_and_for_an_upgrade_at_the_kit_s_tag() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let dir = testing::TestDir::new("upstream-example-as-shipped");
    copy_shipped(&root, &dir);
    let s = settings::load(&dir).expect("the example as shipped loads");
    std::mem::forget(dir);
    let f = s
        .factories
        .get("acme-web")
        .expect("the example has acme-web");
    assert!(
        f.adapter_client_cert.is_none() && f.adapter_client_key.is_none(),
        "the example as shipped names neither half of the client pair"
    );
    assert!(
        s.gateway
            .as_ref()
            .is_none_or(|g| g.adapter_listen.is_none()),
        "the example as shipped names no adapter listener"
    );
    for release in [kit_tag(), PAST_THE_KIT] {
        assert_eq!(
            push_for(&s, &open(), release),
            Ok(None),
            "{release}: a factory the example ships takes no upstream, be it the create's tag or the upgrade's"
        );
    }
}

/// The example tree copied as it ships, with no certificate and no line
/// put back: what the opt in of the shipped example promises, asked of
/// the very text.
fn copy_shipped(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).expect("the shipped example: cannot make the copy");
    for e in std::fs::read_dir(from).expect("the shipped example: cannot read the tree") {
        let e = e.expect("the shipped example: one entry");
        let t = to.join(e.file_name());
        if e.file_type()
            .expect("the shipped example: one type")
            .is_dir()
        {
            copy_shipped(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), &t).expect("the shipped example: one file");
        }
    }
}
