//! One module owns what industry knows about annexes: the names, the key,
//! the header and the pins (#2259, epic #2155 item 1).
//!
//! An annex is one of our plants that industry includes: Obeya today, and
//! only Obeya until a second one comes (#2260). Every other crate asks
//! this module rather than naming an annex itself: the architecture check
//! `annex-names` counts the names outside this file, at a floor with a
//! written owner each, and the count can only fall.
//!
//! What lives here is the knowledge, not the settings: an entry is
//! `[annex.<name>]`, its plant's own table is `[annex.<name>.plant]`, and
//! Obeya's view of them is [`obeya`](super::obeya); the container's recipe
//! is service-containers' own; both read their names from here. Obeya's
//! routes are under `/annex/obeya/` since #2263, the prefix built from
//! [NAME] at the door; the `tehas-obeya` project name is not an annex name
//! in the sense of this module. The registry is this file's list: [KNOWN] names what industry
//! knows, [GRANTS] is the grant words a `[annex.<name>]` entry may hold,
//! and [name_refused] is the word on a name. 2.0's names for Obeya's
//! settings are read no more since 2.1 (#2263): [retired] says what to
//! write in their place.

use serde::{Deserialize, Serialize};

/// The annexes industry knows: every `[annex.<name>]` must name one of
/// these, and every `[workshop] annexes` entry must be registered under
/// one. Fail closed: a name outside this list is refused, not guessed.
pub const KNOWN: [&str; 1] = [NAME];

/// The grant words an `[annex.<name>]` entry may hold (epic #2155 item
/// 5): what the annex may ask of a person's factory. An entry's `grants`
/// is empty unless written; anything outside this list is refused.
pub const GRANTS: [&str; 9] = [
    "person",
    "tickets.read",
    "tickets.write",
    "queue.read",
    "queue.write",
    "releases.read",
    "releases.write",
    "events",
    "factory.read",
];

/// The word reserved as an annex name and never one: an embedded plugin
/// names its annex and the annex's release version in its manifest as
/// `requires.annex`, so a manifest could not tell an annex of that name
/// from the field itself (plugin standard std4, section 11).
const RESERVED: &str = "annex";

/// Why `name` may not be an annex's name, or None when it may. A name is
/// kebab-case, is not the reserved word, is not one of industry's own
/// names, and names an annex in [KNOWN]. Sentences for the load build on
/// this.
pub fn name_refused(name: &str) -> Option<String> {
    if !crate::is_name(name) {
        return Some(format!(
            "annex {name:?} is not a name (lowercase letters, digits and -)"
        ));
    }
    if name == RESERVED {
        return Some(format!(
            "annex {name:?} is reserved: a plugin manifest names its annex in \
             requires.annex, so the word annex can never be an annex name"
        ));
    }
    if KNOWN.contains(&name) {
        return None;
    }
    if let Some(why) = crate::reserved_factory_name(name) {
        return Some(why);
    }
    Some(format!(
        "annex {name} is not an annex industry knows; the registry holds {}",
        KNOWN.join(", ")
    ))
}

/// The registered annex `name`, as its `[annex.<name>]` entry says
/// (epic #2155 item 2). None when nothing registers it; being on a list
/// without an entry is refused by the load.
pub fn registered<'a>(s: &'a crate::Settings, name: &str) -> Option<&'a Annex> {
    s.annexes.get(name)
}

/// Which annexes `factory` is on: its own `[workshop] annexes`, else
/// industry's, else none. Every name here is registered: the load refuses
/// a list that names one that is not.
pub fn listed(s: &crate::Settings, factory: &str) -> Vec<String> {
    s.factories
        .get(factory)
        .and_then(|f| f.annexes.clone())
        .or_else(|| s.workshop.as_ref().map(|w| w.annexes.clone()))
        .unwrap_or_default()
}

/// What one `[annex.<name>]` entry says: where the plant is, what it may
/// ask of a factory, the release industry runs of it when it runs one,
/// and what one person may use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annex {
    /// `[annex.<name>] url`: the origin the workshop reaches the plant at.
    pub url: String,
    /// `[annex.<name>] listen`: where the plant listens in the container
    /// industry runs it in. Any plant industry runs has one; Obeya needs
    /// it (#2263).
    pub listen: Option<std::net::SocketAddr>,
    /// `[annex.<name>] grants`: empty unless written; every word from [GRANTS].
    pub grants: Vec<String>,
    /// The pin, present when industry runs the plant.
    pub release: Option<Release>,
    /// What one person may use.
    pub limits: Limits,
}

/// `[annex.<name>.release]`: the tag of the plant's release industry runs,
/// and the file in the settings repository that holds the minisign public
/// key its files are signed with. Obeya's pin is one of these.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub tag: String,
    /// Relative to the settings repository.
    pub key: String,
}

/// What one person may use of an annex. Obeya's limits are these, and a
/// `[annex.<name>.limits]` writes the same fields (epic item 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub messages_per_10_minutes: u32,
    pub tokens_per_person_per_day: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            messages_per_10_minutes: 30,
            tokens_per_person_per_day: 2_000_000,
        }
    }
}

/// Obeya's name: the annex name, the container's name and the user that
/// runs its service. No project may take it. `industry annex apply obeya`
/// runs its recipe (#2263).
pub const NAME: &str = "obeya";

/// The header of annex `name`'s entry in `industry.toml`, as a person
/// writes it: `[annex.<name>]`, or `[annex.<name>.<table>]` for one of
/// its tables. Sentences that name a section build it here, never from a
/// literal.
pub fn section(name: &str, table: Option<&str>) -> String {
    match table {
        None => format!("[annex.{name}]"),
        Some(t) => format!("[annex.{name}.{t}]"),
    }
}

/// The table of an entry that holds its plant's own settings, those the
/// plant reads and industry writes for it (#2263): one checker per known
/// annex reads it, and an annex with none refuses it.
pub(crate) const PLANT: &str = "plant";

/// The release that first reads none of 2.0's names for Obeya's
/// settings: the refusals of [retired] say it.
const RETIRED_SINCE: &str = "2.1";

/// The heading of deploy/README.md that walks a host running Obeya on
/// 2.0 through the upgrade (#2335): Obeya out on 2.0, the upgrade, Obeya
/// back in 2.1's names. Each sentence of [retired] ends with it, as 2.0's
/// `industry upgrade` relays them from 2.1's check; the docs test holds
/// the heading to the guide.
const GUIDE_FROM_2_0: &str = "Obeya from 2.0";

/// The sentences for 2.0's names of Obeya's settings that `text` still
/// holds, one per name: `[obeya]` (its `.limits` and `.release` are
/// inside it) in industry.toml, and `[workshop] obeya` in industry.toml
/// and in a factory.toml. 2.1 reads none of them, and none as a
/// fallback (#2263): the load refuses them, so a host that upgrades
/// with one is stopped before anything changes. Each says what to write
/// and where a host on 2.0 reads how to get there ([GUIDE_FROM_2_0], #2335). A
/// factory's `obeya = false` is `annexes = []`, not a deleted line: a
/// factory with no list takes industry.toml's. `file` names the file
/// in each sentence; `top_level` is whether the file may hold sections
/// of industry's own (industry.toml does, a factory.toml does not).
pub(crate) fn retired(file: &str, text: &str, top_level: bool) -> Vec<String> {
    let Ok(top) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    let guide = format!("(deploy/README.md, {GUIDE_FROM_2_0:?})");
    let mut out = Vec::new();
    if top_level && top.contains_key(NAME) {
        out.push(format!(
            "{file}: [{NAME}] is not read since {RETIRED_SINCE}: write it as {}; \
             a host on 2.0 takes Obeya out before the upgrade {guide}",
            section(NAME, None)
        ));
    }
    if top
        .get("workshop")
        .and_then(toml::Value::as_table)
        .is_some_and(|w| w.contains_key(NAME))
    {
        let off = if top_level {
            // The file's own name, so the deletion is never read as
            // advice for a factory's line (#2443).
            format!("delete it from {file}")
        } else {
            "write annexes = [], as without a list the factory takes industry.toml's".to_owned()
        };
        out.push(format!(
            "{file}: [workshop] {NAME} is not read since {RETIRED_SINCE}: \
             where it was true, write annexes = [{NAME:?}]; where it was false, {off}; \
             a host on 2.0 takes it out before the upgrade {guide}"
        ));
    }
    out
}

/// The header an annex's request carries its key in at the workshop's
/// door, beside [ANNEX_HEADER], and the workshop's own asks of the annex
/// carry the same key in (#2263, both directions): one header for every
/// annex, named for none.
pub const ANNEX_KEY_HEADER: &str = "x-industry-annex-key";

/// The header an annex's request names itself with at the workshop's
/// door (epic #2155 item 4, #2261): which annex is calling. Its key,
/// [key_env]'s variable, rides with it and opens only this annex's
/// routes; a name the workshop's door is not serving is refused alike.
pub const ANNEX_HEADER: &str = "x-industry-annex";

/// The header each answer of the workshop's annex door carries, refusals
/// too: the served APIs and their versions, `obeya=2.0,view-list=2.0,...`
/// (docs/specs/2026-12-01-ui-layer.md, section 11.3, #2226), so an annex
/// reads what the industry it calls serves.
pub const APIS_HEADER: &str = "x-industry-apis";

/// The variable in industry's secrets holding the key of the annex named
/// [NAME]: what [key_env] gives for it. It is the one variable of Obeya's
/// key, read by the workshop and written for the plant (#2263).
pub const ANNEX_OBEYA_KEY: &str = "INDUSTRY_ANNEX_OBEYA_KEY";

/// The variable in industry's secrets holding annex `name`'s key: the
/// epic's one key per annex (item 4), the name in its caps. A name
/// outside [KNOWN] has no key to read: the door asks the registry first.
pub fn key_env(name: &str) -> String {
    format!(
        "INDUSTRY_ANNEX_{}_KEY",
        name.to_ascii_uppercase().replace('-', "_")
    )
}

#[cfg(test)]
mod tests {
    use super::{
        ANNEX_HEADER, ANNEX_KEY_HEADER, ANNEX_OBEYA_KEY, GRANTS, NAME, key_env, name_refused,
        retired, section,
    };

    #[test]
    fn the_annex_key_variable_is_the_name_in_its_caps() {
        // One key per annex (epic item 4): the name, in caps, with hyphens
        // for underscores, inside the fixed dress. The one registered
        // name's variable is spelled by its own const, so a reader who
        // knows the name knows the file to write.
        assert_eq!(key_env(NAME), ANNEX_OBEYA_KEY);
        assert_eq!(key_env("my-plant"), "INDUSTRY_ANNEX_MY_PLANT_KEY");
        // The header is the same dress over the fixed word, pinned the
        // way the section test pins the others.
        assert_eq!(ANNEX_HEADER, format!("x-industry-{}", "annex"));
        // The key's header is the name header's, with `-key`: named for
        // no annex, so every annex's key rides in it (#2263).
        assert_eq!(ANNEX_KEY_HEADER, format!("{ANNEX_HEADER}-key"));
    }

    #[test]
    fn the_section_names_are_the_annex_name_in_its_dress() {
        // The entry and its tables are the annex's name in their brackets
        // under `annex`; a reader that knows the name knows where to look,
        // and a rename of the annex cannot leave a section behind.
        assert_eq!(section(NAME, None), format!("[annex.{}]", NAME));
        assert_eq!(
            section(NAME, Some("release")),
            format!("[annex.{}.release]", NAME)
        );
    }

    #[test]
    fn the_retired_names_are_said_once_each_and_nothing_else() {
        // 2.0's section and its flag, each with the sentence that says
        // what to write; the old section's own tables are inside it and
        // say nothing more. A file with neither says nothing.
        let old = format!(
            "[{NAME}]\nurl = \"x\"\n[{NAME}.limits]\n[{NAME}.release]\n\
             [workshop]\n{NAME} = true\n"
        );
        let said = retired("industry.toml", &old, true);
        assert_eq!(
            said,
            [
                format!(
                    "industry.toml: [{NAME}] is not read since 2.1: write it as \
                     [annex.{NAME}]; a host on 2.0 takes Obeya out before the upgrade \
                     (deploy/README.md, \"Obeya from 2.0\")"
                ),
                format!(
                    "industry.toml: [workshop] {NAME} is not read since 2.1: where it \
                     was true, write annexes = [\"{NAME}\"]; where it was false, delete it \
                     from industry.toml; \
                     a host on 2.0 takes it out before the upgrade \
                     (deploy/README.md, \"Obeya from 2.0\")"
                ),
            ]
        );
        // A factory.toml holds no section of industry's: only its flag is
        // read for a sentence there.
        // There a false flag is an empty list, never a deleted line,
        // which would take industry.toml's list.
        let said = retired("f/factory.toml", &old, false);
        assert_eq!(said.len(), 1);
        assert!(
            said[0].contains(
                "where it was false, write annexes = [], as without a list the \
                 factory takes industry.toml's;"
            ),
            "{said:?}"
        );
        let new = format!("[annex.{NAME}]\nurl = \"x\"\n[workshop]\nannexes = [\"{NAME}\"]\n");
        assert!(retired("industry.toml", &new, true).is_empty());
        // A file that is no TOML is the parser's to refuse, not this.
        assert!(retired("industry.toml", "[", true).is_empty());
    }

    #[test]
    fn the_name_word_takes_known_names_and_refuses_the_rest() {
        assert_eq!(name_refused(NAME), None);
        assert!(
            name_refused("Obeya").is_some_and(|why| why.contains("is not a name")),
            "uppercase is no name"
        );
        assert!(
            name_refused("gateway").is_some_and(|why| why.contains("industry's own name")),
            "a name industry runs itself is refused before the registry is asked"
        );
        assert!(
            name_refused("yokoten")
                .is_some_and(|why| why.contains("is not an annex industry knows")),
            "an unknown annex is refused, not guessed"
        );
    }

    #[test]
    fn the_grant_words_are_the_epics_list() {
        // The nine words of epic #2155 item 5, in its order. A change here
        // is a change to the epic, not to a mood.
        assert_eq!(
            GRANTS,
            [
                "person",
                "tickets.read",
                "tickets.write",
                "queue.read",
                "queue.write",
                "releases.read",
                "releases.write",
                "events",
                "factory.read",
            ]
        );
    }
}
