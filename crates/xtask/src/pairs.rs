//! `cargo xtask pairs check`: what moved from industry to the Interface is
//! offered by exactly one of the two (std5 C12, tehas-app/tehas-interface#33).
//!
//! Each repository records its features in `.tehas/features.toml` (std5 C11).
//! A feature of the Interface that took over one of industry's names it in
//! `replaces`. The two records are read as a release would ship them:
//! industry's from this tree, the Interface's from cargo's checkout of the
//! commit that `Cargo.lock` pins.
//!
//! It runs before a tag is made (AGENTS.md, "Releasing industry"). It is no
//! step of `scripts/verify.sh`: it is red for as long as both offer a part,
//! and a move is built in steps.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde::de::IgnoredAny;
use toml::value::Datetime;

/// The record, from the root of either repository.
const RECORD: &str = ".tehas/features.toml";

/// This repository, as a `replaces` names it.
const HERE: &str = "tehas-industry";

/// A feature record, with the rules that [`judge`] stands on: no table and no
/// key that is not known, so a misspelt `replaces` is not passed by. The
/// others, such as a `retire-by` that has passed, are the published tool's
/// (`tehas_flags check`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    #[serde(default)]
    features: BTreeMap<String, Feature>,
    /// The features that are gone, each with the release that removed it.
    #[serde(default)]
    removed: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Feature {
    state: State,
    replaces: Option<String>,
    #[serde(rename = "description")]
    _description: String,
    #[serde(rename = "added")]
    _added: Datetime,
    #[serde(rename = "retire-by")]
    _retire_by: Option<IgnoredAny>,
    #[serde(rename = "why")]
    _why: Option<IgnoredAny>,
    #[serde(rename = "removal")]
    _removal: Option<IgnoredAny>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Building,
    Experimental,
    Shipped,
    Retiring,
}

/// The step, on the checkout at `root`: a line for each pair that holds, and
/// everything that does not as the error.
pub fn run(root: &Path) -> Result<(), String> {
    let (good, bad) = compared(root, xtask::surface::checkout(root).as_deref());
    for line in good {
        println!("{line}");
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(bad.join("\n"))
    }
}

/// What stands of the records in the two folders: the lines of what holds or
/// is passed over, and of what fails. A record that is not read leaves the
/// other one still looked at.
fn compared(root: &Path, interface: Result<&Path, &String>) -> (Vec<String>, Vec<String>) {
    let ours = read(root);
    let theirs = match interface {
        Ok(folder) => read(folder),
        Err(why) => Err(format!("the Interface's {RECORD} was not found: {why}")),
    };
    match (ours, theirs) {
        (Ok(ours), Ok(theirs)) => judge(&ours, &theirs),
        (ours, theirs) => {
            let unread = [ours.err(), theirs.err()].into_iter().flatten();
            (Vec::new(), unread.map(|e| format!("FAIL  {e}")).collect())
        }
    }
}

/// The record of the repository at `folder`.
fn read(folder: &Path) -> Result<Record, String> {
    let path = folder.join(RECORD);
    std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|text| parse(&text))
        .map_err(|e| format!("{} does not read: {e}", path.display()))
}

fn parse(text: &str) -> Result<Record, String> {
    let record: Record = toml::from_str(text).map_err(|e| e.to_string())?;
    if let Some(name) = record
        .removed
        .keys()
        .find(|n| record.features.contains_key(*n))
    {
        return Err(format!("{name} is both a feature and removed"));
    }
    for (name, feature) in &record.features {
        if let Some(old) = &feature.replaces
            && !old
                .split_once(':')
                .is_some_and(|(repository, old)| is_name(repository) && is_name(old))
        {
            return Err(format!(
                "{name} replaces {old:?}, which is no <repository>:<feature>"
            ));
        }
    }
    Ok(record)
}

/// Whether `text` is a name in kebab-case.
fn is_name(text: &str) -> bool {
    let word = |w: &str| {
        !w.is_empty()
            && w.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    };
    text.starts_with(|c: char| c.is_ascii_lowercase()) && text.split('-').all(word)
}

/// Whether what the Interface's record `theirs` says it replaces fits
/// industry's record `ours`: the lines of what holds or is passed over, and
/// of every failure. With no pair of the two there is nothing to say ok to.
fn judge(ours: &Record, theirs: &Record) -> (Vec<String>, Vec<String>) {
    let (mut good, mut bad) = (Vec::new(), Vec::new());
    let mut taken: BTreeMap<&str, &str> = BTreeMap::new();
    let mut pairs = 0;
    for (new, feature) in &theirs.features {
        let Some(replaced) = feature.replaces.as_deref() else {
            continue;
        };
        if let Some(first) = taken.insert(replaced, new) {
            bad.push(format!(
                "FAIL  {first} and {new} of the Interface both replace {replaced}: a feature is \
                 replaced by one"
            ));
        }
        let Some((HERE, old)) = replaced.split_once(':') else {
            good.push(format!(
                "skip  {new} of the Interface replaces {replaced}, of another repository: not \
                 looked at here"
            ));
            continue;
        };
        pairs += 1;
        let here = ours.features.contains_key(old);
        // An unfinished feature is off in a release, the old one too.
        let offered = ours
            .features
            .get(old)
            .is_some_and(|f| matches!(f.state, State::Shipped | State::Retiring));
        let removed = ours.removed.get(old);
        let failures = bad.len();
        let mut fail = |why: String| bad.push(format!("FAIL  {new} of the Interface {why}"));
        match feature.state {
            State::Shipped | State::Retiring if here => fail(format!(
                "is out and {old} is still a feature of industry: a person could be offered \
                 both. What to do: take the code of {old} out of industry, and move its name in \
                 {RECORD} to [removed] with the release that goes without it"
            )),
            State::Building if !offered => fail(format!(
                "is still building and industry does not offer {old}: nobody offers it. What to \
                 do: ship {new} in the same set, or keep {old} until then"
            )),
            State::Experimental => fail(format!(
                "is experimental and replaces {old}: an experimental feature replaces nothing, \
                 since a person could have both"
            )),
            _ => {}
        }
        if !here && removed.is_none() {
            fail(format!(
                "replaces {old}, which industry never recorded: {RECORD} has it neither under \
                 [features] nor under [removed]"
            ));
        }
        if bad.len() == failures {
            good.push(match removed {
                Some(release) => format!(
                    "ok    {new} of the Interface is out, and industry's {old} is removed in \
                     {release}"
                ),
                None => format!(
                    "ok    {new} of the Interface is still building, and industry offers {old}"
                ),
            });
        }
    }
    if pairs == 0 {
        bad.push(format!(
            "FAIL  no pair: no feature in the {RECORD} of the pinned Interface replaces one of \
             {HERE}, so nothing was compared, and this is no pass"
        ));
    }
    (good, bad)
}

#[cfg(test)]
mod tests;
