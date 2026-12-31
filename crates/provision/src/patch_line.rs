//! Which releases of tehas beside the one that industry carries it takes a
//! factory to, by what stands in the release's own signed package. Pure: bytes
//! in, a refusal out.
//!
//! The gateway answers every factory behind it by the lists of the plugin that
//! the carried release holds: the questions, the routes, the hosts, the forms
//! of tokens and the host that git may reach. So a later final of the carried
//! final's minor is taken only where its package holds the same lists and its
//! `api/requires.json` names no later industry. A release before the carried
//! one is taken where the gateway knows each question of it.

use std::collections::BTreeMap;

use queue::milestone::{Tag, release_tag};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;

use crate::layout::tehas_member_if_there;

/// The file of a package that names the lowest industry it needs, and the most
/// bytes it may have.
const REQUIRES: &str = "api/requires.json";
const REQUIRES_MAX: u64 = 1024;
/// The one form of [`REQUIRES`] that this industry reads.
const REQUIRES_API: u64 = 1;
/// The file of a package that holds the plugin's lists. The carried one has
/// some 40 KiB.
const LISTS: &str = "api/plugins-default";
const LISTS_MAX: u64 = 4 * 1024 * 1024;
/// The one form of [`LISTS`] that this industry reads.
const LISTS_API: u64 = 1;
/// What this industry knows of a plugin's entry and the gateway does not go by. A member
/// that stands neither here nor in [`Lists`] may be a rule of a later gateway.
const NOT_GONE_BY: [&str; 23] = [
    "at",
    "blessed",
    "by",
    "commit",
    "container_hosts",
    "dist_sha256",
    "docs",
    "external",
    "grants",
    "kit_names",
    "kit_sha256",
    "label",
    "manifest_sha256",
    "policy",
    "refusal",
    "repo",
    "routes_sha256",
    "settle_seconds",
    "state",
    "tests",
    "vendor",
    "version",
    "wasm",
];
/// The same of what stands beside a plugin's entry.
const BESIDE_ENTRY: [&str; 2] = ["expires", "list_serial"];

#[derive(Deserialize)]
struct Requires {
    api: u64,
    industry: Option<String>,
}

#[derive(Deserialize)]
struct Form {
    api: u64,
}

#[derive(Deserialize)]
struct List {
    #[serde(rename = "api")]
    _api: u64,
    entries: Vec<Listed>,
    #[serde(flatten)]
    more: BTreeMap<String, IgnoredAny>,
}

#[derive(Deserialize)]
struct Listed {
    plugin: String,
    entry: Lists,
    #[serde(flatten)]
    more: BTreeMap<String, IgnoredAny>,
}

/// What the gateway goes by, of one plugin's entry. The order of the questions
/// says nothing; the order in the others counts as a difference, which asks for
/// an industry too many and never lets a stopped plugin through.
#[derive(Deserialize)]
struct Lists {
    #[serde(default)]
    operations: BTreeMap<String, String>,
    #[serde(default)]
    reach: Option<Value>,
    #[serde(default)]
    origins: Option<Value>,
    #[serde(default)]
    token_shapes: Option<Value>,
    #[serde(default)]
    git_root: Option<Value>,
    #[serde(flatten)]
    more: BTreeMap<String, IgnoredAny>,
}

impl Lists {
    /// The members that differ from `other`'s, as the file names them.
    fn differ(&self, other: &Lists) -> Vec<&'static str> {
        [
            ("operations", self.operations != other.operations),
            ("reach", self.reach != other.reach),
            ("origins", self.origins != other.origins),
            ("token_shapes", self.token_shapes != other.token_shapes),
            ("git_root", self.git_root != other.git_root),
        ]
        .into_iter()
        .filter_map(|(name, differs)| differs.then_some(name))
        .collect()
    }
}

/// `list` in the one form that this industry reads.
fn read(list: &[u8]) -> Result<List, String> {
    let unread = |e: serde_json::Error| format!("it does not read: {e}");
    let form: Form = serde_json::from_slice(list).map_err(unread)?;
    if form.api != LISTS_API {
        return Err(format!(
            "it has the form {}, and this industry reads {LISTS_API}",
            form.api
        ));
    }
    serde_json::from_slice(list).map_err(unread)
}

/// No member of `list` is one that this industry does not know: it could be a rule that
/// its gateway does not keep.
fn all_known(list: &List) -> Result<(), String> {
    let unknown = |more: &BTreeMap<String, IgnoredAny>, known: &[&str], of: &str| match more
        .keys()
        .find(|name| !known.contains(&name.as_str()))
    {
        None => Ok(()),
        Some(name) => Err(format!(
            "it has the member {name}{of}, which this industry does not know"
        )),
    };
    unknown(&list.more, &[], "")?;
    for e in &list.entries {
        let of = format!(" of {}", e.plugin);
        unknown(&e.more, &BESIDE_ENTRY, &of)?;
        unknown(&e.entry.more, &NOT_GONE_BY, &of)?;
    }
    Ok(())
}

/// The lists of each plugin in `read`. A plugin named twice is refused: which of
/// the two counts cannot be told.
fn lists(read: List) -> Result<BTreeMap<String, Lists>, String> {
    let mut found = BTreeMap::new();
    for listed in read.entries {
        if let Some(_twice) = found.insert(listed.plugin.clone(), listed.entry) {
            return Err(format!("it names {} twice", listed.plugin));
        }
    }
    Ok(found)
}

/// Where a release stands beside the carried one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Beside {
    /// The carried one, or one of the two is no release: nothing is asked.
    Same,
    Before,
    /// A later final of the minor of a carried final.
    Patch,
    /// Any other later one: industry does not know it.
    Past,
}

/// Where `tag` stands beside `known`, the tehas industry carries.
pub(crate) fn beside(tag: &str, known: &str) -> Beside {
    let (Some(tag), Some(known)) = (Tag::parse(tag), Tag::parse(known)) else {
        return Beside::Same;
    };
    let minor = |t: Tag| (t.version.major, t.version.minor);
    match tag.cmp(&known) {
        std::cmp::Ordering::Equal => Beside::Same,
        std::cmp::Ordering::Less => Beside::Before,
        std::cmp::Ordering::Greater
            if tag.pre.is_none() && known.pre.is_none() && minor(tag) == minor(known) =>
        {
            Beside::Patch
        }
        std::cmp::Ordering::Greater => Beside::Past,
    }
}

/// Why no factory is moved to the release `tag`, whose checked package is
/// `tarball`, by an industry of version `own` that carries `known` with the
/// plugin lists `carried`.
pub(crate) fn fits(
    tarball: &[u8],
    tag: &str,
    known: &str,
    own: &str,
    carried: &str,
) -> Result<(), String> {
    match beside(tag, known) {
        Beside::Same => Ok(()),
        Beside::Before => asks_nothing_new(tarball, tag, known, carried),
        Beside::Patch | Beside::Past => {
            needs(tarball, tag, own).and_then(|()| same_lists(tarball, tag, known, carried))
        }
    }
}

/// The refusal of a move to `tag` for the reason `why` of [`fits`].
pub(crate) fn industry_first(why: &str, tag: &str) -> String {
    format!(
        "{why}; nothing was changed. Industry first, then its factories: run sudo industry \
         upgrade, to a release that knows {tag}, then the same command again"
    )
}

/// The package names no industry later than `own`. One that does not say it is
/// refused: a guess could stop a factory.
fn needs(tarball: &[u8], tag: &str, own: &str) -> Result<(), String> {
    let unread = |why: String| {
        format!("the package of tehas {tag} does not say which industry it needs: {why}")
    };
    let bytes = tehas_member_if_there(tarball, tag, REQUIRES, REQUIRES_MAX)
        .map_err(unread)?
        .ok_or_else(|| unread(format!("it has no {REQUIRES}")))?;
    let read: Requires = serde_json::from_slice(&bytes)
        .map_err(|e| unread(format!("{REQUIRES} does not read: {e}")))?;
    if read.api != REQUIRES_API {
        return Err(unread(format!(
            "{REQUIRES} has the form {}, and this industry reads {REQUIRES_API}",
            read.api
        )));
    }
    let lowest = read.industry.as_deref().and_then(release_tag);
    let lowest = lowest.ok_or_else(|| unread(format!("{REQUIRES} names no release of it")))?;
    let runs = Tag::parse(own).ok_or_else(|| unread(format!("this one, {own}, is no release")))?;
    if runs < lowest {
        return Err(format!(
            "the package of tehas {tag} needs industry v{lowest} or a later one, and this is v{runs}"
        ));
    }
    Ok(())
}

/// The package holds the lists that the gateway goes by, and nothing more that may be one.
fn same_lists(tarball: &[u8], tag: &str, known: &str, carried: &str) -> Result<(), String> {
    let unread = |why: String| format!("the plugin lists of tehas {tag}, {LISTS}: {why}");
    let bytes = tehas_member_if_there(tarball, tag, LISTS, LISTS_MAX)
        .map_err(unread)?
        .ok_or_else(|| unread("its package has none".to_owned()))?;
    let theirs = read(&bytes).map_err(unread)?;
    all_known(&theirs).map_err(unread)?;
    let theirs = lists(theirs).map_err(unread)?;
    let ours = read(carried.as_bytes()).and_then(lists);
    let ours = ours.map_err(carried_unread)?;
    let mut names: Vec<&String> = ours.keys().chain(theirs.keys()).collect();
    names.sort();
    names.dedup();
    let differ: Vec<String> = names
        .into_iter()
        .filter_map(|name| match (ours.get(name), theirs.get(name)) {
            (Some(ours), Some(theirs)) => {
                let members = ours.differ(theirs);
                (!members.is_empty()).then(|| format!("{name}: {}", members.join(", ")))
            }
            (Some(_), None) => Some(format!("{name}: left out")),
            (None, _) => Some(format!("{name}: new")),
        })
        .collect();
    if differ.is_empty() {
        return Ok(());
    }
    Err(format!(
        "the plugin lists of tehas {tag} are not those of {known}, which this industry carries \
         ({}): its gateway would refuse the factory what differs",
        differ.join("; ")
    ))
}

/// The gateway knows each question that the package's plugin asks. A package
/// without lists is of a release whose plugin asks the gateway none.
fn asks_nothing_new(tarball: &[u8], tag: &str, known: &str, carried: &str) -> Result<(), String> {
    let unread = |why: String| format!("the plugin lists of tehas {tag}, {LISTS}: {why}");
    let Some(bytes) = tehas_member_if_there(tarball, tag, LISTS, LISTS_MAX).map_err(unread)? else {
        return Ok(());
    };
    let theirs = read(&bytes).and_then(lists).map_err(unread)?;
    let ours = read(carried.as_bytes()).and_then(lists);
    let ours = ours.map_err(carried_unread)?;
    let new: Vec<&str> = theirs
        .iter()
        .flat_map(|(plugin, theirs)| {
            let known = ours.get(plugin).map(|o| &o.operations);
            theirs
                .operations
                .iter()
                .filter(move |(name, hash)| known.and_then(|k| k.get(*name)) != Some(*hash))
                .map(|(name, _)| name.as_str())
        })
        .collect();
    let Some(first) = new.first() else {
        return Ok(());
    };
    Err(format!(
        "the plugin of tehas {tag} asks {} questions that {known}, which this industry carries, \
         does not list, {first} among them: its gateway would refuse them",
        new.len()
    ))
}

fn carried_unread(why: String) -> String {
    format!("the plugin lists that this industry carries: {why}")
}

#[cfg(test)]
mod tests;
