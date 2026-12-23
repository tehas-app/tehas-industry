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

/// The lines pushed for `words` to a factory that the entry names, or does not.
fn push(words: &[&str], on: bool) -> Vec<(String, String)> {
    let (root, mut s) = with_a_plugin("");
    if on {
        let name = s.factories.keys().next().unwrap().clone();
        drop(root);
        s = with_a_plugin(&format!("grants = \"view\"\nfactories = [{name:?}]\n")).1;
    }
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
    assert_eq!(push(&words, true), Vec::<(String, String)>::new());
    // The install, the upgrade and the config check push for the kit's
    // words, and no vendored kit lists the fleet word yet: a kit that does
    // turns this red, and a factory then gets the lines of what is on for it.
    assert!(!words.contains(&factory_api::PLUGIN_FLEET));
}

/// The push reads the yes from the settings (#3232): a factory of the fleet
/// word that the entry names gets the plugin's lines, and one it doesn't name
/// gets none.
#[test]
fn a_factory_the_entry_names_gets_its_lines_and_another_none() {
    let mut words = kit_words();
    words.extend(factory_api::PLUGIN_WORDS);
    assert_eq!(push(&words, false), Vec::<(String, String)>::new());
    let (_root, s) = with_a_plugin("");
    let name = s.factories.keys().next().unwrap();
    let (_root, s) = with_a_plugin(&format!("grants = \"view\"\nfactories = [{name:?}]\n"));
    let lines = provision::create::plugin_push(&s, &s.factories[name], &words).unwrap();
    assert_eq!(
        lines,
        [
            (
                "TEHAS_PLUGINS".to_owned(),
                format!("review=https://github.com/tehas-app/tehas-plugin-review@{C1}")
            ),
            (
                "TEHAS_PLUGIN_GRANTS_REVIEW".to_owned(),
                format!("{C1} view")
            )
        ]
    );
}
