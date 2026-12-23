//! The plugin lines the push writes ([`provision::create::plugin_push`])
//! are gated by the `plugin-fleet` word alone (#1760, spec
//! `2026-12-07-plugin-page.md`, "What industry reads from a factory"). The
//! install, the upgrade and the config check hold the push to the vendored
//! kit's words ([`factory_api::kit_words`]), not to the live factory's
//! `tehas api`: with the kit's words the push writes no plugin line, and
//! with the plugin words added it writes the lines as the settings write
//! them.

use factory_api::kit_words;

const C1: &str = "0123456789abcdef0123456789abcdef01234567";

/// The example tree with one plugin in its `[[plugin]]` list, `yes` the
/// last lines of its entry, loaded.
fn with_a_plugin(yes: &str) -> (testing::TestDir, settings::Settings) {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let root = testing::TestDir::new("provision-plugin-push");
    let copy = root.join("settings");
    settings::copy(&example, &copy, false).unwrap();
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&copy, settings::adapter_cert_set);
    let toml = copy.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!(
            "{text}\n[[plugin]]\nname = \"review\"\nrepo = \"https://github.com/tehas-app/tehas-plugin-review\"\ncommit = \"{C1}\"\nceiling = \"view\"\n{yes}"
        ),
    )
    .unwrap();
    let s = settings::load(&copy).unwrap();
    (root, s)
}

fn push(words: &[&str]) -> Vec<(String, String)> {
    let (_root, s) = with_a_plugin("");
    let f = s.factories.values().next().unwrap();
    provision::create::plugin_push(&s, f, words).unwrap()
}

/// The kit's factory is managed, and the push writes it no plugin line.
#[test]
fn a_factory_of_the_kit_s_words_gets_no_plugin_line() {
    let words = kit_words();
    let api = factory_api::Api::parse(
        &serde_json::json!({"api": 1, "repo": "acme/acme-web", "features": words}).to_string(),
    )
    .unwrap();
    api.check_manageable().unwrap();
    assert_eq!(push(&words), Vec::<(String, String)>::new());
    // The install, the upgrade and the config check push for the kit's
    // words, and no vendored kit lists the fleet word yet: a kit that does
    // turns this red, and every factory then gets the plugin lines.
    assert!(!words.contains(&factory_api::PLUGIN_FLEET));
}

/// A factory that also lists the plugin words gets the lines as the
/// settings write them.
#[test]
fn a_factory_of_the_plugin_fleet_gets_the_plugin_lines() {
    let mut words = kit_words();
    words.extend(factory_api::PLUGIN_WORDS);
    let (_root, s) = with_a_plugin("");
    let f = s.factories.values().next().unwrap();
    let want = s
        .plugin_lines(f, &settings::PluginState::default())
        .unwrap();
    assert!(!want.is_empty());
    assert_eq!(push(&words), want);
    assert_eq!(
        want.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        ["TEHAS_PLUGINS", "TEHAS_PLUGINS_OFF"]
    );
}

/// The push reads the yes from the settings: a factory the entry names gets
/// the grants, and nothing is off (#3232).
#[test]
fn a_factory_the_entry_names_gets_its_grants() {
    let mut words = kit_words();
    words.extend(factory_api::PLUGIN_WORDS);
    let (_root, s) = with_a_plugin("");
    let name = s.factories.keys().next().unwrap();
    let (_root, s) = with_a_plugin(&format!("grants = \"view\"\nfactories = [{name:?}]\n"));
    let lines = provision::create::plugin_push(&s, &s.factories[name], &words).unwrap();
    assert_eq!(
        lines[1..],
        [(
            "TEHAS_PLUGIN_GRANTS_REVIEW".to_owned(),
            format!("{C1} view")
        )]
    );
}
