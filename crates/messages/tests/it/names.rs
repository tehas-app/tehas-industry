//! The names a message can carry.

use messages::{FactoryName, Kind, Login};

#[test]
fn each_kind_reads_back_from_its_word() {
    for kind in Kind::ALL {
        assert_eq!(Kind::of(kind.as_str()), Some(kind));
    }
}

#[test]
fn an_unknown_kind_is_no_kind() {
    for word in ["", "Note", "note ", "request-update", "event"] {
        assert_eq!(Kind::of(word), None, "{word:?}");
    }
}

#[test]
fn a_login_in_another_case_is_the_same_person() {
    assert_eq!(Login::new("Some-One"), Login::new("some-one"));
    assert_ne!(Login::new("some-one"), Login::new("some-two"));
}

/// An app can have the name of a person.
#[test]
fn an_app_is_not_the_person_of_its_name() {
    assert_ne!(Login::new("acme"), Login::new("acme[bot]"));
    assert_eq!(Login::new("Acme[bot]"), Login::new("acme[bot]"));
}

/// By the settings' own rule, which its tests hold.
#[test]
fn a_text_that_the_settings_take_for_no_name_is_no_factory() {
    for name in ["web", "acme-web", "x1"] {
        assert_eq!(FactoryName::new(name).unwrap().as_str(), name);
    }
    for text in ["", "Web", "a_b", "-a", "a:b", "a/b", "a b", "a\nb"] {
        assert_eq!(FactoryName::new(text), None, "{text:?}");
    }
}

#[test]
fn a_text_that_can_be_no_login_is_none() {
    for text in ["", "two words", "-a", "a/b", "a\nb"] {
        assert!(Login::new(text).is_none(), "{text:?}");
    }
}
