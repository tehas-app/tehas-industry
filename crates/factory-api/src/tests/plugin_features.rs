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

/// The vendored kit's tag, read from the PIN the pull wrote, so a
/// factory built as of the kit's release names the tag the folder holds
/// at every pin.
fn kit_pin() -> &'static str {
    include_str!("../../../../vendor/tehas/PIN").trim()
}

/// A factory of the vendored kit's release: its `tehas api --json` lists
/// exactly the words of the kit's `api/features.txt`.
fn kit_factory() -> crate::Api {
    crate::Api::parse(
        &serde_json::json!({"api": 1, "tehas": kit_pin(), "repo": "acme/acme-web", "features": kit_words()})
            .to_string(),
    )
    .unwrap()
}

/// The kit's words with `adapter-upstream` taken out: the fixture of a kit
/// that does not list it, as every kit was before its words opened the
/// adapter upstream's path.
/// The laws of the closed path read these, so the path stays tested while
/// the vendored kit lists the word.
fn kit_words_without_adapter_upstream() -> Vec<&'static str> {
    kit_words()
        .into_iter()
        .filter(|w| *w != crate::ADAPTER_UPSTREAM)
        .collect()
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

/// The vendored kit, at the tag its PIN names, lists the adapter upstream's word
/// (#1773), so the push writes the four `TEHAS_ADAPTER_UPSTREAM*` lines for
/// a factory that names an upstream. The word is in no list of industry's,
/// as a factory that has it is managed on the upstream path alone and
/// never needs it: it is not what industry holds a factory to.
#[test]
fn the_adapter_upstream_word_is_open_on_the_kit_and_in_no_list() {
    assert_eq!(crate::ADAPTER_UPSTREAM, "adapter-upstream");
    assert!(kit_words().contains(&crate::ADAPTER_UPSTREAM));
    assert!(kit_factory().has(crate::ADAPTER_UPSTREAM));
    assert!(!crate::NEEDED.contains(&crate::ADAPTER_UPSTREAM));
    assert!(!crate::OPTIONAL.contains(&crate::ADAPTER_UPSTREAM));
    assert!(!crate::PLUGIN_WORDS.contains(&crate::ADAPTER_UPSTREAM));
}

/// A kit whose words lack the word keeps the upstream closed: its factory
/// is managed all the same and its api does not have the word. The push's
/// own laws hold the closed path; this one holds the fixture those laws
/// read to a kit of the kit's own shape, the word taken out and nothing
/// else.
#[test]
fn a_kit_without_the_word_keeps_the_upstream_closed() {
    let words = kit_words_without_adapter_upstream();
    assert!(!words.contains(&crate::ADAPTER_UPSTREAM));
    assert!(
        kit_words().contains(&crate::ADAPTER_UPSTREAM),
        "the fixture is only a fixture while the kit lists the word"
    );
    let api = crate::Api::parse(
        &serde_json::json!({"api": 1, "tehas": "v2.1.0-beta.1", "repo": "acme/acme-web", "features": words})
            .to_string(),
    )
    .unwrap();
    api.check_manageable().unwrap();
    assert!(!api.has(crate::ADAPTER_UPSTREAM));
}
