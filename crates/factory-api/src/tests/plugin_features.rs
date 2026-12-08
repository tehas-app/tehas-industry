//! The two plugin feature words join [`crate::NEEDED`], not
//! [`crate::OPTIONAL`] (spec `2026-12-07-plugin-page.md`, "What industry
//! reads from a factory"): a factory that lacks either is not managed, and
//! the push and the list carry have one path and no other.

#[test]
fn the_plugin_words_join_needed_not_optional() {
    assert!(
        crate::NEEDED.contains(&crate::PLUGIN_FLEET),
        "plugin-fleet is not a word industry needs"
    );
    assert!(
        crate::NEEDED.contains(&crate::PLUGIN_LIST),
        "plugin-list is not a word industry needs"
    );
    assert!(!crate::OPTIONAL.contains(&crate::PLUGIN_FLEET));
    assert!(!crate::OPTIONAL.contains(&crate::PLUGIN_LIST));
}

/// Every word of the table is named once, the two new ones included.
#[test]
fn every_word_of_needed_is_named_once() {
    let seen: Vec<&str> = crate::NEEDED.to_vec();
    for (i, w) in seen.iter().enumerate() {
        assert!(!seen[..i].contains(w), "{w} is in NEEDED twice");
    }
}
