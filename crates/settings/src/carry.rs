// @generated once; since then names are added here by hand, each with its law.
// The old public names that 2.2 renamed and that are still read, each with its
// new one: (kind, old, new). A name goes from here only with a release that says
// so one release ahead.
// A reader that meets an old name answers with the new one and says so.

/// Every carried name: kind, old, new.
#[rustfmt::skip]
pub const CARRY: &[(&str, &str, &str)] = &[
    ("setting", "[github]", "[adapter]"),
];

/// The new name an old one of this kind became, if it is carried.
pub fn current(kind: &str, old: &str) -> Option<&'static str> {
    CARRY
        .iter()
        .find(|(k, o, _)| *k == kind && *o == old)
        .map(|(_, _, n)| *n)
}

/// The release that brought the new names and calls the old ones deprecated.
pub const DEPRECATED_IN: &str = "2.2";

/// The deprecation notice for an old name, if it is carried: the one
/// line a loader prints or logs when it meets it.
pub fn notice(kind: &str, old: &str) -> Option<String> {
    current(kind, old).map(|new| still_read(kind, old, new))
}

/// The words of the notice for an old name that is still read. They name no
/// release that ends it: that release is said one release ahead, when there
/// is one.
pub(crate) fn still_read(kind: &str, old: &str, new: &str) -> String {
    format!(
        "{kind} `{old}` is deprecated since {DEPRECATED_IN}: use `{new}`. The old name is still \
         read; a later release ends that and says so one release ahead."
    )
}
