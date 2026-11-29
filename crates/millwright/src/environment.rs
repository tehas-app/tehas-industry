//! The process environment as text, for the verbs that read all of it.
//!
//! `std::env::vars` panics on a variable whose name or value is not Unicode,
//! and its panic message prints that name or value: a secret's, as like as
//! not, into a pass's transcript. These read `vars_os` instead.

use std::ffi::OsString;

/// The pairs of `vars` whose name and value are both Unicode. The others
/// are left out unsaid: a verb that needs one finds it unset, as it would
/// any other missing setting.
pub fn unicode_vars(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> impl Iterator<Item = (String, String)> {
    vars.into_iter()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
}

/// [`unicode_vars`] of this process's environment.
pub fn process_vars() -> impl Iterator<Item = (String, String)> {
    unicode_vars(std::env::vars_os())
}
