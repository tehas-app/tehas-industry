//! The process environment as text, for the verbs that read all of it.
//!
//! `std::env::vars` panics on a variable whose name or value is not Unicode,
//! and its panic message prints that name or value: a secret's, as like as
//! not, into a pass's transcript. These read `vars_os` instead.
//!
//! A setting of the millwright's that is not Unicode stops the read. Left
//! out, it would read as unset, and an unset setting is often a default: no
//! `-i` for ssh, the default reach or folder. The verb fails closed instead
//! (AGENTS.md hard rule 2).

use std::ffi::OsString;
use std::fmt;

/// Where the millwright's settings start: a dropped variable named so stops
/// the read. The one place the prefix is written; the rest of the crate asks
/// [`is_setting`].
pub(crate) const OURS: &str = "MW_";

/// Whether `name` names a setting of the millwright's.
pub(crate) fn is_setting(name: &str) -> bool {
    name.starts_with(OURS)
}

/// A variable of the millwright's whose name or value is not Unicode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotUnicode {
    name: String,
}

impl NotUnicode {
    /// The variable's name, read lossily. Never its value.
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for NotUnicode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Quoted with escapes, so a name with a line break or a terminal
        // control cannot write a line of its own.
        write!(
            f,
            "industry-millwright: the variable {:?} is not UTF-8: the millwright's settings must be, so nothing starts until it is set again or unset",
            self.name
        )
    }
}

/// The pairs of `vars` whose name and value are both Unicode. Another pair
/// is left out unsaid, and a verb that needs it finds it unset, unless its
/// name, read lossily, starts with `MW_`: that one is the error.
pub fn unicode_vars(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> Result<Vec<(String, String)>, NotUnicode> {
    let mut out = Vec::new();
    for (k, v) in vars {
        match (k.into_string(), v.into_string()) {
            (Ok(k), Ok(v)) => out.push((k, v)),
            (k, _) => {
                let name = match k {
                    Ok(k) => k,
                    Err(k) => k.to_string_lossy().into_owned(),
                };
                if is_setting(&name) {
                    return Err(NotUnicode { name });
                }
            }
        }
    }
    Ok(out)
}

/// [`unicode_vars`] of this process's environment.
pub fn process_vars() -> Result<Vec<(String, String)>, NotUnicode> {
    unicode_vars(std::env::vars_os())
}

/// One setting by name: the value when set and Unicode, `None` when unset.
/// A value that is not Unicode is `None` here, unsaid: the verb does not
/// run on one at all, since [`process_vars`] at its edge stopped it. A
/// verb's getter reads through this, never through `std::env::var` (#2013).
pub fn setting(name: &str) -> Option<String> {
    std::env::var_os(name).and_then(|v| v.into_string().ok())
}
