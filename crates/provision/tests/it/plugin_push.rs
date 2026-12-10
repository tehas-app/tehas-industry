//! The plugin lines the push writes ([`provision::create::plugin_push`])
//! are gated by the factory's `plugin-fleet` word alone (#1760, spec
//! `2026-12-07-plugin-page.md`, "What industry reads from a factory"): a
//! factory of the vendored kit's words is managed and gets none, and one
//! that also lists the plugin words gets the lines as the settings write
//! them. The kit's words are read from its `api/features.txt` itself.

const KIT_FEATURES: &str = include_str!("../../../../vendor/tehas/api/features.txt");
const C1: &str = "0123456789abcdef0123456789abcdef01234567";

fn kit_words() -> Vec<&'static str> {
    KIT_FEATURES
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .collect()
}

/// The example tree with one plugin in its `[[plugin]]` list, loaded.
fn with_a_plugin() -> (testing::TestDir, settings::Settings) {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let root = testing::TestDir::new("provision-plugin-push");
    let copy = root.join("settings");
    settings::copy(&example, &copy, false).unwrap();
    let toml = copy.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!(
            "{text}\n[[plugin]]\nname = \"review\"\nrepo = \"https://github.com/tehas-app/tehas-plugin-review\"\ncommit = \"{C1}\"\nceiling = \"view\"\n"
        ),
    )
    .unwrap();
    let s = settings::load(&copy).unwrap();
    (root, s)
}

fn push(words: &[&str]) -> Vec<(String, String)> {
    let (_root, s) = with_a_plugin();
    let f = s.factories.values().next().unwrap();
    provision::create::plugin_push(&s, f, &settings::PluginState::default(), words).unwrap()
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
    // The installed release is the kit's: the install, the upgrade and the
    // config check push for the kit's words.
    assert_eq!(provision::kit_words(), words);
}

/// A factory that also lists the plugin words gets the lines as the
/// settings write them.
#[test]
fn a_factory_of_the_plugin_fleet_gets_the_plugin_lines() {
    let mut words = kit_words();
    words.extend(factory_api::PLUGIN_WORDS);
    let (_root, s) = with_a_plugin();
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
