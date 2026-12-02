//! The factory's own check of its instance settings (host/docs/api.md,
//! "Settings rules", tehas#1879, feature [`SETTINGS_RULES`](crate::SETTINGS_RULES)).
//!
//! A release from tehas v0.29.0 carries its console, which prints its rules
//! with `console settings rules --json` and checks a value with `console
//! settings valid`. Industry asks that console, as the factory's user, before
//! it pushes an `instance.env`, so a value the factory would refuse is refused
//! with the factory's own reason. Industry keeps no copy of a rule: the rules
//! answer says only which settings a load checks and when, and the reason
//! comes from the console.
//!
//! The pairs reach `settings valid` on standard input, each name and value
//! ended by a NUL, and each answer is `0\0\0` for a value the setting takes
//! or `1\0<reason>\0` for one it refuses, in the same order.

use crate::{Error, V1};
use serde::Deserialize;
use std::collections::BTreeMap;

/// The console, from the release's directory (`~/tehas/current` on the
/// factory's machine).
pub const CONSOLE: &str = "libexec/console";

/// The console's arguments that print the rules.
pub fn rules_args() -> Vec<String> {
    ["settings", "rules", "--json"].map(str::to_owned).to_vec()
}

/// The console's arguments that check the pairs on standard input.
pub fn valid_args() -> Vec<String> {
    ["settings", "valid"].map(str::to_owned).to_vec()
}

/// When a load checks a setting. One industry does not know is
/// [`When::Unknown`], and such a setting is sent to the console to check
/// whatever its value, so the console, not industry, decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub(crate) enum When {
    /// It has a default, so it always holds something.
    Always,
    /// When the instance gives it a value.
    Given,
    /// When the instance names it, even with an empty value.
    Named,
    /// When a command requires it.
    Required,
    /// A rule tehas names that industry does not know.
    #[serde(other)]
    Unknown,
}

/// One row of the rules.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Rule {
    pub(crate) name: String,
    /// The shape's name, such as `repo` or `one-of`. Industry never checks
    /// a value by it: the console does.
    pub(crate) rule: String,
    pub(crate) when: When,
    /// The value a load uses when the instance leaves the setting out.
    #[serde(default)]
    pub(crate) default: Option<String>,
    /// The words of a `one-of` row.
    #[serde(default)]
    pub(crate) words: Option<Vec<String>>,
    /// What the check says for a value the rule refuses.
    pub(crate) reason: String,
}

/// `console settings rules --json`, the same as the release's
/// `api/settings-rules.json`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Rules {
    #[allow(dead_code)]
    api: V1,
    /// The settings an instance has to set itself.
    pub(crate) required: Vec<String>,
    /// The suffixes of `PI_ENSEMBLE_MODEL_<ROLE>` and
    /// `PI_ENSEMBLE_PROVIDER_<ROLE>`.
    pub(crate) roles: Vec<String>,
    pub(crate) settings: Vec<Rule>,
}

impl Rules {
    /// The rules the release's console printed on standard output, decoded
    /// and read: `printed` is its bytes, asked by the caller's own line.
    /// Its sibling [`Rules::parse`] reads the JSON a file holds.
    pub fn read(printed: &[u8]) -> Result<Rules, String> {
        Rules::parse(&String::from_utf8_lossy(printed)).map_err(|e| e.to_string())
    }

    pub fn parse(json: &str) -> Result<Self, Error> {
        let rules: Rules = serde_json::from_str(json)?;
        if rules.settings.is_empty() {
            return Err(Error::Json(serde::de::Error::custom(
                "the rules name no setting",
            )));
        }
        Ok(rules)
    }

    fn row(&self, name: &str) -> Option<&Rule> {
        self.settings.iter().find(|r| r.name == name)
    }

    /// The pairs of `values` a load would check, in the order of `values`:
    /// every one with a value, and a `named` setting or one whose `when`
    /// industry does not know even when its value is empty. An empty value
    /// is unset otherwise. A name with no row is sent too: the console takes
    /// anything for it, and the role settings have no row of their own.
    pub fn to_check<'a>(&self, values: &'a BTreeMap<String, String>) -> Vec<(&'a str, &'a str)> {
        values
            .iter()
            .filter(|(name, value)| {
                !value.is_empty()
                    || self
                        .row(name)
                        .is_some_and(|r| matches!(r.when, When::Named | When::Unknown))
            })
            .map(|(n, v)| (n.as_str(), v.as_str()))
            .collect()
    }

    /// The settings of `required` that `values` leaves out or empty.
    pub fn unset_required<'a>(&'a self, values: &BTreeMap<String, String>) -> Vec<&'a str> {
        self.required
            .iter()
            .filter(|name| values.get(*name).is_none_or(|v| v.is_empty()))
            .map(String::as_str)
            .collect()
    }
}

/// Standard input of `console settings valid` for `pairs`. None when a name
/// or value holds a NUL, which the stream cannot carry.
pub fn valid_input(pairs: &[(&str, &str)]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for (name, value) in pairs {
        if name.contains('\0') || value.contains('\0') {
            return None;
        }
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        out.extend_from_slice(value.as_bytes());
        out.push(0);
    }
    Some(out)
}

/// The answers of `console settings valid` to `asked` pairs: None for a value
/// the setting takes, the console's reason for one it refuses. Refused unless
/// there is exactly one answer per pair, each `0` with no reason or `1` with
/// one, so a short or garbled answer never reads as every value taken.
pub fn valid_answers(stdout: &[u8], asked: usize) -> Result<Vec<Option<String>>, Error> {
    let refuse = |why: String| Error::Json(serde::de::Error::custom(why));
    let Some(body) = stdout.strip_suffix(b"\0") else {
        return if asked == 0 && stdout.is_empty() {
            Ok(Vec::new())
        } else {
            Err(refuse("the answer does not end with a NUL".to_owned()))
        };
    };
    let words: Vec<&[u8]> = body.split(|b| *b == 0).collect();
    if words.len() != asked * 2 {
        return Err(refuse(format!(
            "{} answers to {asked} values",
            words.len() / 2
        )));
    }
    words
        .chunks(2)
        .map(|pair| {
            let reason = String::from_utf8_lossy(pair[1]).into_owned();
            match (pair[0], reason.is_empty()) {
                (b"0", true) => Ok(None),
                (b"1", false) => Ok(Some(reason)),
                _ => Err(refuse(format!(
                    "an answer {:?} with the reason {reason:?}",
                    String::from_utf8_lossy(pair[0])
                ))),
            }
        })
        .collect()
}
