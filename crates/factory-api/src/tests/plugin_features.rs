//! The two plugin feature words are neither in [`crate::NEEDED`] nor in
//! [`crate::OPTIONAL`] (spec `2026-12-07-plugin-page.md`, "What industry
//! reads from a factory"): a factory that lacks them is managed, and gets
//! no plugin lines and no plugin approval. The factory word list these
//! laws read is the vendored kit's own `api/features.txt`, never a copy,
//! so no fake can claim a needed word that no released factory sends.

/// The words of the vendored kit's `api/features.txt`, the words a factory
/// of that release lists in `tehas api --json`.
const KIT_FEATURES: &str = include_str!("../../../../vendor/tehas/api/features.txt");

/// The laws parse the kit's file here themselves, never through
/// [`crate::kit_words`]: they must not trust the library's parser they
/// hold the library to. Every other test reads the words through it.
fn kit_words() -> Vec<&'static str> {
    KIT_FEATURES
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .collect()
}

/// A factory of the vendored kit's release: its `tehas api --json` lists
/// exactly the words of the kit's `api/features.txt`.
fn kit_factory() -> crate::Api {
    crate::Api::parse(
        &serde_json::json!({"api": 1, "tehas": "v2.1.0-beta.1", "repo": "acme/acme-web", "features": kit_words()})
            .to_string(),
    )
    .unwrap()
}

/// Every word industry needs is a word the released factory of the
/// vendored kit sends: the list is read from the kit's file itself.
#[test]
fn every_needed_word_is_in_the_vendored_features_list() {
    let words = kit_words();
    assert!(!words.is_empty(), "the vendored features.txt lists no word");
    for w in crate::NEEDED {
        assert!(
            words.contains(&w),
            "{w} is needed and the vendored features.txt does not list it"
        );
    }
}

/// A factory listing exactly the kit's words is managed, and has neither
/// plugin word: it gets no plugin lines and no plugin approval.
#[test]
fn a_factory_of_the_kit_s_words_is_managed() {
    let api = kit_factory();
    api.check_manageable().unwrap();
    assert!(!api.has(crate::PLUGIN_FLEET));
    assert!(!api.has(crate::PLUGIN_LIST));
}

#[test]
fn the_plugin_words_are_neither_needed_nor_optional() {
    for w in [crate::PLUGIN_FLEET, crate::PLUGIN_LIST] {
        assert!(!crate::NEEDED.contains(&w), "{w} is in NEEDED");
        assert!(!crate::OPTIONAL.contains(&w), "{w} is in OPTIONAL");
    }
}

/// Every word of the table is named once.
#[test]
fn every_word_of_needed_is_named_once() {
    let seen: Vec<&str> = crate::NEEDED.to_vec();
    for (i, w) in seen.iter().enumerate() {
        assert!(!seen[..i].contains(w), "{w} is in NEEDED twice");
    }
}

/// The vendored kit's factory does not take the adapter upstream yet
/// (#1773): its words do not list [`crate::ADAPTER_UPSTREAM`], so the push
/// writes no `TEHAS_ADAPTER_UPSTREAM*` line, and the word is in no list of
/// industry's, as a factory without it is managed on the App key path. A
/// kit that lists it turns this red, and the push then writes the pair.
#[test]
fn the_adapter_upstream_word_is_closed_on_the_kit_and_in_no_list() {
    assert_eq!(crate::ADAPTER_UPSTREAM, "adapter-upstream");
    assert!(!kit_words().contains(&crate::ADAPTER_UPSTREAM));
    assert!(!kit_factory().has(crate::ADAPTER_UPSTREAM));
    assert!(!crate::NEEDED.contains(&crate::ADAPTER_UPSTREAM));
    assert!(!crate::OPTIONAL.contains(&crate::ADAPTER_UPSTREAM));
    assert!(!crate::PLUGIN_WORDS.contains(&crate::ADAPTER_UPSTREAM));
}
