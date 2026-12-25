//! One module owns what industry knows about annexes: the names, the key,
//! the header and the pins (#2259, epic #2155 item 1).
//!
//! An annex is one of our plants that industry includes: Obeya, whose entry
//! is written here (#2260), and those the settings register (#3223), which
//! industry does not run yet (#3182). Every other crate asks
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
//! in the sense of this module. The registry is a value the loaded
//! settings carry, [Registry] in `Settings::registry`: each annex industry
//! knows, with the data its recipe reads ([Spec], #2527 A2). [GRANTS] is
//! the grant words a `[annex.<name>]` entry may hold. The word on a name is
//! the registry's own, [Registry::refused]. 2.0's names for Obeya's
//! settings are read no more since 2.1 (#2263): [retired] says what to
//! write in their place.

use serde::{Deserialize, Serialize};

/// The lowercase hex of the SHA-256 of `bytes`, as `sha256sum` writes it.
/// The annex voucher digests a package with it and the annex view compares
/// digests with it, so the shape of a hash on the wire is written once.
pub fn sha256sum_of(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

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

/// The registered annex `name`, as its `[annex.<name>]` entry says
/// (epic #2155 item 2). None when nothing registers it; being on a list
/// without an entry is refused by the load.
pub fn registered<'a>(s: &'a crate::Settings, name: &str) -> Option<&'a Annex> {
    s.annexes.get(name)
}

/// The tags `text`, the text of `industry.toml`, pins the registry's
/// annexes at: each `[annex.<name>.release] tag`, by name; an annex with
/// no release is not among them (#2528). The text alone is read, no other
/// file of the tree, so a reader that read the file once has the pins of
/// exactly those bytes: the workshop's view site keys what it keeps on
/// them. Err, with the sentence, when the text is not industry.toml as
/// the load reads it, holds 2.0's Obeya settings, names an annex industry
/// does not know or pins a tag that is not a release tag; the load
/// refuses each of these too.
pub fn pins(text: &str) -> Result<std::collections::BTreeMap<String, String>, String> {
    if let Some(why) = retired("industry.toml", text, true).into_iter().next() {
        return Err(why);
    }
    let file: crate::IndustryFile =
        toml::from_str(text).map_err(|e| crate::parse_error("industry.toml", e))?;
    let (registry, problems) = Registry::of(&file.annex);
    if let Some(why) = problems.into_iter().next() {
        return Err(why);
    }
    let mut out = std::collections::BTreeMap::new();
    for (name, a) in file.annex {
        if let Some(why) = registry.refused(&name) {
            return Err(format!("industry.toml: {why}"));
        }
        let Some(r) = a.release else { continue };
        if !crate::is_tag(&r.tag) || crate::Tag::parse(&r.tag).is_none() {
            return Err(format!(
                "industry.toml: annex {name:?} release tag {:?} is not a release tag, vX.Y.Z",
                r.tag
            ));
        }
        out.insert(name, r.tag);
    }
    Ok(out)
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
#[derive(Clone, Debug, PartialEq)]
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
    /// `[annex.<name>] slot`: which of the [SLOTS] addresses on the bridge
    /// is the annex's (#3224). One the settings register has it when industry
    /// runs it; Obeya's address is its own and has none.
    pub slot: Option<u8>,
    /// `[annex.<name>.plant]` of an annex the settings register: the plant's
    /// own settings, which industry hands on and does not read. None for
    /// Obeya, whose table has a reader.
    pub plant: Option<toml::Table>,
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

/// How many annexes beside Obeya have an address on the bridge: a `slot` is
/// a number from 1 to this.
pub(crate) const SLOTS: u8 = 16;

/// The slot `n` as it is kept, None for a number that is none.
pub(crate) fn slot(n: i64) -> Option<u8> {
    u8::try_from(n).ok().filter(|n| (1..=SLOTS).contains(n))
}

/// What refuses the slots of `annexes`: by name, the `slot` written and
/// whether industry runs the annex. A person gives each its number, and it
/// moves for no other annex, so nothing here picks one: each sentence names
/// one that is free, and no two the same.
pub(crate) fn slots_refused(
    annexes: &std::collections::BTreeMap<&str, (Option<i64>, bool)>,
) -> Vec<String> {
    let own = || annexes.iter().filter(|(name, _)| spec(name).is_none());
    let taken: std::collections::BTreeSet<u8> = own()
        .filter_map(|(_, (written, _))| written.and_then(slot))
        .collect();
    let mut left = (1..=SLOTS).filter(|n| !taken.contains(n));
    let mut free = || {
        left.next().map_or_else(
            || format!("none of the {SLOTS} is free; take an annex out first"),
            |n| format!("{n} is free"),
        )
    };
    let mut refused = |(name, (written, runs)): (&&str, &(Option<i64>, bool))| {
        let entry = section(name, None);
        let why = match (written, runs) {
            (Some(_), _) if spec(name).is_some() => {
                format!("{entry} takes no slot: its address on the bridge is its own")
            }
            (Some(_), false) => format!(
                "{entry} has a slot and no release: only an annex industry runs has an address on the bridge"
            ),
            (None, true) if spec(name).is_none() => format!(
                "{entry} needs slot, a number from 1 to {SLOTS} that no other annex has, for its address on the bridge: {}",
                free()
            ),
            (&Some(n), true) => {
                let Some(kept) = slot(n) else {
                    return Some(format!(
                        "{entry} slot {n} is not a number from 1 to {SLOTS}: {}",
                        free()
                    ));
                };
                let (first, _) =
                    own().find(|(_, (other, _))| other.and_then(slot) == Some(kept))?;
                if first == name {
                    return None;
                }
                // Which of them came first is not known here, and the one
                // that runs already must keep its number.
                format!(
                    "{} and {entry} both have slot {n}: give the one you added another, {}",
                    section(first, None),
                    free()
                )
            }
            (None, _) => return None,
        };
        Some(why)
    };
    annexes
        .iter()
        .filter_map(&mut refused)
        .map(|why| format!("industry.toml: {why}"))
        .collect()
}

/// The word an own plant's folders, unit and user carry before the annex's
/// name, so that no annex name is a system folder or user in its container.
const DRESS: &str = "tehas-";

/// The longest name an annex registered by settings may have: a Linux user
/// name holds 32 characters, and its user is [DRESS] and the name.
const NAME_MAX: usize = 32 - DRESS.len();

/// The longest name a program industry installs may have.
const PROGRAM_MAX: usize = 64;

/// The most a plant table industry only hands on may hold, in bytes of TOML.
const PLANT_MAX: usize = 16 * 1024;

/// Obeya's name: the annex name, the container's name and the user that
/// runs its service. No project may take it. `industry annex apply obeya`
/// runs its recipe (#2263).
pub const NAME: &str = "obeya";

/// The label an annex's view site carries after its name,
/// `<annex>-view` (#2528): the exact name the workshop serves the
/// annex's embedded plugin files on, read only, from the copy industry
/// vouched for. A sibling of the factories' sites, never a name under
/// one, and no factory may take it ([crate::reserved_factory_name]).
pub const VIEW_LABEL: &str = "-view";

/// The plant whose own settings an entry reads, and whose `config.json`
/// industry writes for it (#2527 A2, epic #2155 items 1 to 3). What an
/// annex's plant reads is its own contract, so the word is the registry's,
/// and the code of the recipe holds none: an entry says which plant's
/// checker and config the apply uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plant {
    /// `[annex.obeya]` and its `[annex.obeya.plant]` table, written into
    /// Obeya's `config.json` as 2.0's `[obeya]` was.
    Obeya,
    /// An annex the settings register (#3223): its plant table is its own,
    /// kept as written and read by no code here.
    Own,
}

/// One annex of the registry, as data: what industry needs to run its
/// plant, and the names, paths and words its container is built with
/// (#2527 A2, epic #2155 item 3). The recipe of `industry annex apply`
/// reads the entry: a second annex of the same dress needs its entry here
/// and its plant's settings arm, not a second recipe. Every path follows the
/// dress of a plant industry runs: its state under `/var/lib`, its
/// settings, config and secrets under `/etc`, its unit under
/// `/etc/systemd/system`; each is written out rather than built from
/// [name], so an annex that breaks the dress is data too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    /// The annex's name, as `[annex.<name>]` writes it.
    pub name: &'static str,
    /// `owner/repo`: where the annex's releases are.
    pub repo: &'static str,
    /// The program its package's tarball holds. In the older form of a
    /// release, which Obeya's alone may have, also the front of each file's
    /// name and the word each is signed under; else the repository's name is.
    pub program: &'static str,
    /// The plant whose settings and config this entry reads.
    pub plant: Plant,
    /// What the annex is called in a sentence a person reads: its own name,
    /// as its own module and guide say it.
    pub guide: &'static str,
    /// The kind of release the refusal of an undeclared one names, article
    /// and all: what a person is told to set the tag to.
    pub release_words: &'static str,
    /// How the annex's key is named in a refusal.
    pub key_words: &'static str,
    /// The variable in industry's secrets holding its key: [key_env]'s for
    /// [name], written out so the recipe holds no `String`.
    pub key_env: &'static str,
    /// The variable that 2.0 held its key in, for an annex that 2.0 had: only
    /// the copies left under it are looked for.
    pub key_env_2_0: Option<&'static str>,
    /// The container, and the user that runs the service in it: [name].
    pub user: &'static str,
    /// The service's state directory, and the mode it is made with.
    pub state: &'static str,
    pub state_mode: &'static str,
    /// What the service reads and cannot write: root's, read through its
    /// group.
    pub settings_dir: &'static str,
    /// What the service reads as its own config.
    pub config: &'static str,
    /// The directory its secrets are put in.
    pub secrets: &'static str,
    /// The file of mode 600 the unit's environment reads its key from.
    pub key_file: &'static str,
    /// The service's unit, and the directory its drop-ins go in.
    pub unit: &'static str,
    pub drop_ins: &'static str,
    /// The command that shows the unit's process, for the sandbox check.
    pub status_sh: &'static str,
    /// The step name that says what the install brings.
    pub install_words: &'static str,
    /// The useradd step name, and the enable, restart, answer and turn-off
    /// step names, whole.
    pub user_words: &'static str,
    pub enable_words: &'static str,
    pub restart_words: &'static str,
    pub answer_words: &'static str,
    pub turn_off_words: &'static str,
    /// What the container is called in the address refusals.
    pub container_words: &'static str,
    /// The whole refusal of a plant that did not run under its sandbox.
    pub no_sandbox_words: &'static str,
    /// What the plant's files and program say when nothing changed.
    pub applied_words: &'static str,
    /// The workshop's served route the apply asks, for this annex.
    pub served_route: &'static str,
    /// The workshop's half of the names check, in the plant's own words.
    pub workshop_calls_words: &'static str,
    pub workshop_needed_words: &'static str,
}

/// Obeya's entry: tehas-obeya from its own repository, run as it has been
/// since 2.1, with every name, path and word the recipe reads said here
/// (#2527 A2). A reader that needs one of its facts at compile time, a
/// `const` of its own, asks this; one with the settings asks their
/// [Registry], and one with none asks [spec].
pub const OBEYA: Spec = Spec {
    name: NAME,
    repo: "tehas-app/tehas-annex-obeya",
    program: "tehas-obeya",
    plant: Plant::Obeya,
    guide: "Obeya",
    release_words: "an Obeya release",
    key_words: "Obeya's key",
    key_env: ANNEX_OBEYA_KEY,
    key_env_2_0: Some("INDUSTRY_OBEYA_KEY"),
    user: NAME,
    state: "/var/lib/tehas-obeya",
    state_mode: "0700",
    settings_dir: "/etc/tehas-obeya",
    config: "/etc/tehas-obeya/config.json",
    secrets: "/etc/tehas-obeya/secrets",
    key_file: "/etc/tehas-obeya/key.env",
    unit: "tehas-obeya.service",
    drop_ins: "/etc/systemd/system/tehas-obeya.service.d",
    status_sh: "cat /proc/$(systemctl show -p MainPID --value tehas-obeya.service)/status",
    install_words: "install the trusted roots",
    user_words: "make Obeya's user",
    enable_words: "start Obeya at boot",
    restart_words: "start Obeya with what was written",
    answer_words: "see Obeya answer",
    turn_off_words: "turn Obeya off",
    container_words: "Obeya's container",
    no_sandbox_words: "Obeya did not run under its sandbox (NoNewPrivs and no capabilities), so it is stopped, will not start at boot, and nothing is recorded as applied",
    applied_words: "Obeya's files and program: already applied",
    served_route: "/annex/obeya/serves",
    workshop_calls_words: "Obeya's calls would not reach it",
    workshop_needed_words: "Obeya",
};

/// The annexes written in the code, the one list of them: what a registry
/// holds with no settings read.
const BUILT_IN: [&Spec; 1] = [&OBEYA];

/// The registry: every annex industry knows, each with the data its recipe
/// reads (#2527 A2), in the order they are applied and shown. Every
/// `[annex.<name>]` is one of these, by its name or by its `repo`, and every `[workshop] annexes`
/// entry must be registered under one. A value the load gives the settings
/// (`Settings::registry`), so a reader that has the settings asks theirs:
/// the built-in ones, then each the settings register (#3223). Read as a slice of
/// its entries; only this module can make one that differs from the default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registry(Vec<Spec>);

impl Default for Registry {
    /// The annexes known with no settings read.
    fn default() -> Registry {
        Registry(BUILT_IN.into_iter().copied().collect())
    }
}

impl std::ops::Deref for Registry {
    type Target = [Spec];

    fn deref(&self) -> &[Spec] {
        &self.0
    }
}

impl Registry {
    /// The annex `name`'s entry, or None when the registry holds none: fail
    /// closed, a name outside the registry is refused, not guessed.
    pub fn spec(&self, name: &str) -> Option<&Spec> {
        self.iter().find(|s| s.name == name)
    }

    /// The built-in annexes, and each `[annex.<name>]` of `file` whose `repo`
    /// registers it, in name order; and what refuses the rest
    /// (#3223). An entry with neither key registers nothing: the word on its
    /// name is [Registry::refused]'s.
    pub(crate) fn of(
        file: &std::collections::BTreeMap<String, crate::AnnexFile>,
    ) -> (Registry, Vec<String>) {
        let mut registry = Registry::default();
        let mut problems = Vec::new();
        for (name, a) in file {
            if spec(name).is_some() {
                for (key, written) in [("repo", &a.repo), ("program", &a.program)] {
                    if written.is_some() {
                        problems.push(format!(
                            "industry.toml: {} takes no {key}: industry has its own entry for {name}",
                            section(name, None)
                        ));
                    }
                }
                continue;
            }
            if a.repo.is_none() && a.program.is_none() {
                continue;
            }
            if let Some(why) = refused_name(name) {
                problems.push(format!("industry.toml: {why}"));
                continue;
            }
            match own(name, a.repo.as_deref(), a.program.as_deref()) {
                Ok(spec) => registry.0.push(spec),
                Err(why) => problems.extend(why),
            }
        }
        for a in registry.iter() {
            let site = format!("{}{VIEW_LABEL}", a.name);
            if registry.spec(&site).is_some() {
                problems.push(format!(
                    "industry.toml: annex {site:?} is named as annex {}'s view site; pick another",
                    a.name
                ));
            }
            // The code's own entries come first and are never at fault.
            let shares =
                |b: &&Spec| b.name != a.name && (b.name == a.program || b.program == a.program);
            if a.plant == Plant::Own
                && let Some(b) = registry.iter().find(shares)
            {
                problems.push(format!(
                    "industry.toml: annex {:?} program {:?} is annex {}'s name or program; pick another",
                    a.name, a.program, b.name
                ));
            }
        }
        (registry, problems)
    }

    /// The annex a project named `name` would share a name with: its
    /// container's, or its view site's. The built-in ones are held by
    /// [`crate::reserved_factory_name`], settings or none.
    pub(crate) fn holds(&self, name: &str) -> Option<&Spec> {
        self.iter()
            .find(|a| matches!(name.strip_prefix(a.name), Some("" | VIEW_LABEL)))
    }

    /// Why `name` may not be an annex's name, or None when it may. A name is
    /// kebab-case, is not the reserved word, is not one of industry's own
    /// names, and names an annex of this registry. Sentences for the load
    /// build on this.
    pub fn refused(&self, name: &str) -> Option<String> {
        if self.spec(name).is_some() {
            return None;
        }
        refused_name(name).or_else(|| {
            Some(format!(
                "annex {name} is not an annex industry knows; the registry holds {}",
                self.iter().map(|a| a.name).collect::<Vec<_>>().join(", ")
            ))
        })
    }
}

/// Why no annex may ever be named `name`, whatever registers it.
fn refused_name(name: &str) -> Option<String> {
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
    crate::reserved_factory_name(name)
}

/// [Registry::spec] of the registry with no settings read: for the command
/// line and the recipe, which are asked with none at hand.
pub fn spec(name: &str) -> Option<&'static Spec> {
    BUILT_IN.into_iter().find(|s| s.name == name)
}

/// The entry of annex `name` the settings register with `repo`, and
/// `program` where it is not the name: every name, path and word else
/// follows from its name, in the dress of a plant industry runs (#3223).
fn own(name: &str, repo: Option<&str>, program: Option<&str>) -> Result<Spec, Vec<String>> {
    let entry = section(name, None);
    let dressed = format!("{DRESS}{name}");
    let mut problems = Vec::new();
    if !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        problems.push(format!(
            "industry.toml: annex {name:?} starts with no letter, as its container's name must"
        ));
    }
    if name.len() > NAME_MAX {
        problems.push(format!(
            "industry.toml: annex {name:?} is longer than {NAME_MAX} characters: its user on the host \
             is {DRESS} and the name, and a user name holds 32"
        ));
    }
    if name == crate::WORKSHOP_CONTAINER {
        problems.push(format!(
            "industry.toml: annex {name:?} is named as industry's own container; pick another"
        ));
    }
    match repo {
        None => problems.push(format!(
            "industry.toml: {entry} needs repo: owner/repo, where its releases are"
        )),
        Some(r) if !is_owner_repo(r) => problems.push(format!(
            "industry.toml: annex {name:?} repo {r:?} is not owner/repo"
        )),
        Some(_) => {}
    }
    let program = program.unwrap_or(name);
    if !is_program_of(name, program) {
        problems.push(format!(
            "industry.toml: annex {name:?} program {program:?} is not the annex's own: \
             {name}, {dressed} or {name}-<word>, never {name}{VIEW_LABEL}"
        ));
    }
    if program.len() > PROGRAM_MAX {
        problems.push(format!(
            "industry.toml: annex {name:?} program is longer than {PROGRAM_MAX} characters"
        ));
    }
    let (Some(repo), true) = (repo, problems.is_empty()) else {
        return Err(problems);
    };
    let settings_dir = format!("/etc/{dressed}");
    let unit = format!("{dressed}.service");
    Ok(Spec {
        name: kept(name),
        repo: kept(repo),
        program: kept(program),
        plant: Plant::Own,
        guide: kept(name),
        release_words: kept(&format!("a release of {name}")),
        key_words: kept(&format!("{name}'s key")),
        key_env: kept(&key_env(name)),
        key_env_2_0: None,
        user: kept(&dressed),
        state: kept(&format!("/var/lib/{dressed}")),
        state_mode: OBEYA.state_mode,
        settings_dir: kept(&settings_dir),
        config: kept(&format!("{settings_dir}/config.json")),
        secrets: kept(&format!("{settings_dir}/secrets")),
        key_file: kept(&format!("{settings_dir}/key.env")),
        unit: kept(&unit),
        drop_ins: kept(&format!("/etc/systemd/system/{unit}.d")),
        status_sh: kept(&format!(
            "cat /proc/$(systemctl show -p MainPID --value {unit})/status"
        )),
        install_words: OBEYA.install_words,
        user_words: kept(&format!("make {name}'s user")),
        enable_words: kept(&format!("start {name} at boot")),
        restart_words: kept(&format!("start {name} with what was written")),
        answer_words: kept(&format!("see {name} answer")),
        turn_off_words: kept(&format!("turn {name} off")),
        container_words: kept(&format!("{name}'s container")),
        no_sandbox_words: kept(&format!(
            "{name} did not run under its sandbox (NoNewPrivs and no capabilities), so it is \
             stopped, will not start at boot, and nothing is recorded as applied"
        )),
        applied_words: kept(&format!("{name}'s files and program: already applied")),
        served_route: kept(&format!("/annex/{name}/serves")),
        workshop_calls_words: kept(&format!("{name}'s calls would not reach it")),
        workshop_needed_words: kept(name),
    })
}

/// Whether annex `name` may call its program `program`, which names files
/// industry installs: the name, the name after [DRESS], or the name and one
/// word, which is not its view site's.
fn is_program_of(name: &str, program: &str) -> bool {
    if program == name || program.strip_prefix(DRESS) == Some(name) {
        return true;
    }
    program
        .strip_prefix(name)
        .filter(|rest| *rest != VIEW_LABEL)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|word| crate::is_name(word) && !word.contains('-'))
}

/// Whether `r` is `owner/repo` and nothing else.
fn is_owner_repo(r: &str) -> bool {
    r.split('/').count() == 2 && crate::is_repo_path(r) && !r.split('/').any(|p| p.starts_with('-'))
}

/// `s` for the life of the process, each distinct text kept once. An entry
/// is read as the code's own is, `&'static str` throughout, and a program
/// that loads the settings again and again keeps no second copy: what is
/// kept grows only with the entries a person writes.
fn kept(s: &str) -> &'static str {
    static KEPT: std::sync::Mutex<std::collections::BTreeSet<&'static str>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    let mut all = KEPT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(had) = all.get(s) {
        return had;
    }
    let new: &'static str = Box::leak(s.to_owned().into_boxed_str());
    all.insert(new);
    new
}

/// The plant table of annex `name` industry only hands on: refused over
/// [PLANT_MAX], measured as TOML.
pub(crate) fn plant_too_large(name: &str, plant: &toml::Table) -> Option<String> {
    (plant.to_string().len() > PLANT_MAX).then(|| {
        format!(
            "industry.toml: {} is over {} KiB, the most industry hands on",
            section(name, Some(PLANT)),
            PLANT_MAX / 1024
        )
    })
}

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
             a host on 2.0 takes Obeya out before the upgrade, and where people use \
             Obeya takes the guide's steps 1 to 5 in one go, pinning Obeya v2.0.0 or later {guide}",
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

/// The header a relayed call carries the framed version in, a word with
/// two readings. From the page to the workshop's relay route it is the
/// view site's own version, the `/_v/<version>/` the view was loaded from,
/// the first 16 hex digits of the plugin's package digest, which no annex
/// knows. From the relay to the annex it is the release tag that version
/// maps to, the tag the settings pin the annex at, such as `v2.0.0`: the
/// relay checks the digest against the view site and sends the tag in its
/// place. An annex that does not serve that release answers with
/// [RELAY_HEADER] `reload`.
pub const FRAMED_HEADER: &str = "x-industry-framed";

/// The header that says the word a relayed call ends with. An annex's
/// answer carries it as `reload` when the annex does not serve the framed
/// version, whatever the status; the relay then ends the call `reload`,
/// and the view's element offers the person a reload. The workshop's relay
/// route says its own outcomes to the page in it too: `refused`, `down`,
/// `reload` or `failed`. Any other word of an annex's is not passed on.
pub const RELAY_HEADER: &str = "x-industry-relay";

/// The header each answer of the workshop's annex door carries, refusals
/// too: the served APIs and their versions, `obeya=2.0,view-list=2.0,...`
/// (docs/specs/2026-12-01-ui-layer.md, section 11.3, #2226), so an annex
/// reads what the industry it calls serves.
pub const APIS_HEADER: &str = "x-industry-apis";

/// The header in which a press of one of industry's own pages names the
/// person the page was drawn for. It is here beside the others since the
/// names of these headers are constants of one module; no annex sends it.
pub const LOGIN_HEADER: &str = "x-industry-login";

/// The variable in industry's secrets holding the key of the annex named
/// [NAME]: what [key_env] gives for it. It is the one variable of Obeya's
/// key, read by the workshop and written for the plant (#2263).
pub const ANNEX_OBEYA_KEY: &str = "INDUSTRY_ANNEX_OBEYA_KEY";

/// The variable in industry's secrets holding annex `name`'s key: the
/// epic's one key per annex (item 4), the name in its caps. A name
/// outside the [Registry] has no key to read: the door asks the registry first.
pub fn key_env(name: &str) -> String {
    format!(
        "INDUSTRY_ANNEX_{}_KEY",
        name.to_ascii_uppercase().replace('-', "_")
    )
}

#[cfg(test)]
mod tests {
    use super::{
        ANNEX_HEADER, ANNEX_KEY_HEADER, ANNEX_OBEYA_KEY, GRANTS, NAME, OBEYA, Plant, Registry,
        Spec, key_env, retired, section, spec,
    };

    /// The registry is the one place an annex is named: every entry is known
    /// and asks for itself, with settings and without, and Obeya's entry holds the data its
    /// recipe reads, so the recipe can hold none of it (#2527 A2).
    #[test]
    fn the_registry_holds_every_known_annex_with_the_data_its_recipe_reads() {
        let registry = Registry::default();
        for entry in registry.iter() {
            assert_eq!(
                registry.refused(entry.name),
                None,
                "{} is not known",
                entry.name
            );
            for asked in [registry.spec(entry.name), spec(entry.name)] {
                assert_eq!(asked, Some(entry), "{} asks another entry", entry.name);
            }
        }
        let obeya = spec(NAME).expect("Obeya is registered");
        // The repository: the annex's own, under the organisation, named
        // for it. Split so the test writes no second copy of the name.
        let (organisation, name) = obeya.repo.split_once('/').unwrap();
        assert_eq!(organisation, "tehas-app");
        assert_eq!(name, format!("tehas-annex-{}", obeya.name));
        assert_eq!(obeya.program, "tehas-obeya");
        assert_eq!(obeya.plant, Plant::Obeya);
        assert_eq!(obeya.key_env, ANNEX_OBEYA_KEY);
        assert_eq!(obeya.state, format!("/var/lib/{}", obeya.program));
        assert_eq!(obeya.settings_dir, format!("/etc/{}", obeya.program));
        assert_eq!(obeya.config, format!("{}/config.json", obeya.settings_dir));
        assert_eq!(obeya.secrets, format!("{}/secrets", obeya.settings_dir));
        assert_eq!(obeya.key_file, format!("{}/key.env", obeya.settings_dir));
        assert_eq!(obeya.unit, format!("{}.service", obeya.program));
        assert_eq!(
            obeya.drop_ins,
            format!("/etc/systemd/system/{}.d", obeya.unit)
        );
        assert_eq!(obeya.served_route, format!("/annex/{}/serves", obeya.name));
        // A name the registry holds no entry for has no entry: fail closed.
        assert_eq!(spec("yokoten"), None);
    }

    /// A registry answers for the entries it holds, not for a list written in
    /// the code: one of two annexes knows both, finds each one's own entry,
    /// and names both to a name it does not know (#3223).
    #[test]
    fn a_registry_of_two_annexes_answers_for_both() {
        let second = Spec {
            name: "sample",
            repo: "acme/sample",
            ..OBEYA
        };
        let two = Registry(vec![OBEYA, second]);
        assert_eq!(two.spec("sample"), Some(&second));
        assert_eq!(two.spec(NAME), Some(&OBEYA));
        assert_eq!(two.refused("sample"), None);
        assert_eq!(
            two.refused("other").as_deref(),
            Some(
                format!(
                    "annex other is not an annex industry knows; the registry holds {NAME}, sample"
                )
                .as_str()
            )
        );
        // The one the settings give today knows no such annex.
        assert_eq!(Registry::default().spec("sample"), None);
        assert!(Registry::default().refused("sample").is_some());
    }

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
                     [annex.{NAME}]; a host on 2.0 takes Obeya out before the upgrade, \
                     and where people use Obeya takes the guide's steps 1 to 5 in one go, \
                     pinning Obeya v2.0.0 or later \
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
        let registry = Registry::default();
        assert_eq!(registry.refused(NAME), None);
        assert!(
            registry
                .refused("Obeya")
                .is_some_and(|why| why.contains("is not a name")),
            "uppercase is no name"
        );
        assert!(
            registry
                .refused("gateway")
                .is_some_and(|why| why.contains("industry's own name")),
            "a name industry runs itself is refused before the registry is asked"
        );
        assert!(
            registry
                .refused("yokoten")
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
