// @generated once; since then names are added here by hand, each with its law.
// The old public names of 2.2 and their new ones, read until 2.3: (kind, old, new).
// A reader that meets an old name answers with the new one and says so.

/// Every carried name: kind, old, new.
#[rustfmt::skip]
pub const CARRY: &[(&str, &str, &str)] = &[
    ("setting", "[github]", "[adapter]"),
    ("state", "pull-gh", "pull-adapter"),
];

/// The new name an old one of this kind became, if it is carried.
pub fn current(kind: &str, old: &str) -> Option<&'static str> {
    CARRY
        .iter()
        .find(|(k, o, _)| *k == kind && *o == old)
        .map(|(_, _, n)| *n)
}

/// The release that reads the old names and calls them deprecated.
pub const DEPRECATED_IN: &str = "2.2";

/// The first release that no longer reads them.
pub const REMOVED_IN: &str = "2.3";

/// The deprecation notice for an old name, if it is carried: the one
/// line a loader prints or logs when it meets it.
pub fn notice(kind: &str, old: &str) -> Option<String> {
    current(kind, old).map(|new| {
        format!("{kind} `{old}` is deprecated since {DEPRECATED_IN} and is not read from {REMOVED_IN}: use `{new}`")
    })
}
