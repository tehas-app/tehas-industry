//! Milestones: named major and minor releases (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "Milestones").
//!
//! Pure (AGENTS.md rule 4): the caller reads the project's release tags and
//! its milestones from GitHub, and makes what these functions name.

use std::fmt;

use serde::{Deserialize, Serialize};

const ANIMALS: &str = include_str!("names/animals.txt");
const ADJECTIVES: &str = include_str!("names/adjectives.txt");

/// How many milestones back neither word of a name may repeat.
pub const WINDOW: usize = 50;

/// The animals a name takes, Finnish fauna only.
pub fn animals() -> Vec<&'static str> {
    words(ANIMALS)
}

/// The adjectives a name takes.
pub fn adjectives() -> Vec<&'static str> {
    words(ADJECTIVES)
}

fn words(list: &'static str) -> Vec<&'static str> {
    list.lines()
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .collect()
}

/// A release version, `X.Y.Z`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    /// `X.Y.Z` or `vX.Y.Z`, nothing else.
    pub fn parse(s: &str) -> Option<Version> {
        let mut parts = s.strip_prefix('v').unwrap_or(s).split('.');
        let mut num = || -> Option<u64> {
            let p = parts.next()?;
            if p.is_empty()
                || !p.bytes().all(|b| b.is_ascii_digit())
                || (p.len() > 1 && p.starts_with('0'))
            {
                return None;
            }
            p.parse().ok()
        };
        let v = Version {
            major: num()?,
            minor: num()?,
            patch: num()?,
        };
        parts.next().is_none().then_some(v)
    }

    /// The next minor: what industry makes on its own.
    pub fn next_minor(self) -> Version {
        Version {
            major: self.major,
            minor: self.minor + 1,
            patch: 0,
        }
    }

    /// The next major: only when a person makes the next milestone one.
    pub fn next_major(self) -> Version {
        Version {
            major: self.major + 1,
            minor: 0,
            patch: 0,
        }
    }

    /// The next patch of this version's minor.
    pub fn next_patch(self) -> Version {
        Version {
            patch: self.patch + 1,
            ..self
        }
    }

    /// The milestone it belongs to: its minor. A patch keeps its minor's name.
    pub fn milestone(self) -> Version {
        Version { patch: 0, ..self }
    }

    /// `v0.9.1`, as the tag.
    pub fn tag(self) -> String {
        format!("v{self}")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// A milestone's name: an adjective and an animal, as the lists hold them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub adjective: String,
    pub animal: String,
}

/// The name for the milestone of `version`, given the names of the project's
/// milestones before it, oldest first. Neither word is among the last
/// [`WINDOW`] names; the same history and version give the same name.
pub fn next_name(history: &[Name], version: Version) -> Name {
    let recent = &history[history.len().saturating_sub(WINDOW)..];
    let free = |list: Vec<&'static str>, used: &dyn Fn(&Name) -> &str| -> Vec<&'static str> {
        list.into_iter()
            .filter(|w| !recent.iter().any(|n| used(n) == *w))
            .collect()
    };
    let adjectives = free(adjectives(), &|n| n.adjective.as_str());
    let animals = free(animals(), &|n| n.animal.as_str());
    let seed = fnv(&format!("{}.{}", version.major, version.minor));
    Name {
        adjective: adjectives[(seed % adjectives.len() as u64) as usize].to_owned(),
        // Another stream of the same seed, so the two words do not move together.
        animal: animals[((seed >> 32) % animals.len() as u64) as usize].to_owned(),
    }
}

/// A milestone's title on GitHub: "0.9 Ripeä Ilves".
pub fn title(version: Version, name: &Name) -> String {
    format!(
        "{}.{} {} {}",
        version.major,
        version.minor,
        capital(&name.adjective),
        capital(&name.animal)
    )
}

fn capital(word: &str) -> String {
    let mut c = word.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The milestones to make so that there is a current one and a next one,
/// given the open milestones' versions and the latest release. The current
/// one is the latest release's minor, which takes the patches; the next one
/// is any open milestone after it (a major a person made counts), else the
/// next minor. A major is never made here.
pub fn to_make(open: &[Version], latest: Version) -> Vec<Version> {
    let current = latest.milestone();
    let mut made = Vec::new();
    if !open.iter().any(|v| v.milestone() == current) {
        made.push(current);
    }
    if !open.iter().any(|v| v.milestone() > current) {
        made.push(current.next_minor());
    }
    made
}

/// The version a later milestone a person plans takes: the minor after the
/// last open one, or after the current one when none is open past it (spec
/// `docs/specs/2026-11-12-release-target.md`, "Later milestones").
pub fn later(open: &[Version], latest: Version) -> Version {
    open.iter()
        .map(|v| v.milestone())
        .filter(|v| *v >= latest.milestone())
        .max()
        .unwrap_or(latest.milestone())
        .next_minor()
}

/// What making the next milestone a major renames, as (from, to), in order:
/// the next one becomes the next major, and each later one follows it as
/// that major's next minor, so their order holds. Empty when there is no
/// next one or it is a major already.
pub fn majors(open: &[Version], latest: Version) -> Vec<(Version, Version)> {
    let mut after: Vec<Version> = open
        .iter()
        .map(|v| v.milestone())
        .filter(|v| *v > latest.milestone())
        .collect();
    after.sort();
    after.dedup();
    match after.first() {
        Some(next) if next.major == latest.major => {}
        _ => return Vec::new(),
    }
    let mut to = latest.next_major();
    let mut out = Vec::new();
    for from in after {
        out.push((from, to));
        to = to.next_minor();
    }
    out
}

/// FNV-1a, 64 bits: a stable hash, the same on every machine and release.
pub(crate) fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The version and name a milestone's title holds, as [`title`] writes it:
/// "0.9 Ripeä Ilves". The words come back in the lists' own case. A title of
/// any other shape is not one of industry's milestones.
pub fn parse_title(title: &str) -> Option<(Version, Name)> {
    let mut words = title.split(' ');
    let (major, minor) = words.next()?.split_once('.')?;
    if major.starts_with('v') {
        return None;
    }
    let version = Version::parse(&format!("{major}.{minor}.0"))?;
    let adjective = words.next()?.to_lowercase();
    let animal = words.next()?.to_lowercase();
    if words.next().is_some() {
        return None;
    }
    let known = adjectives().contains(&adjective.as_str()) && animals().contains(&animal.as_str());
    known.then_some((version, Name { adjective, animal }))
}

/// The names of the milestones before `version`, oldest first: what
/// [`next_name`] takes as the history.
pub fn history(titles: &[String], version: Version) -> Vec<Name> {
    let mut named: Vec<(Version, Name)> = titles
        .iter()
        .filter_map(|t| parse_title(t))
        .filter(|(v, _)| *v < version.milestone())
        .collect();
    named.sort_by_key(|(v, _)| *v);
    named.into_iter().map(|(_, n)| n).collect()
}

/// The project's latest release: the highest version among its tags. Tags
/// of any other shape are not releases.
pub fn latest(tags: &[String]) -> Option<Version> {
    tags.iter().filter_map(|t| Version::parse(t)).max()
}

/// The open milestones to close once `latest` is out: every one before the
/// current milestone, which the release left behind.
pub fn to_close(open: &[Version], latest: Version) -> Vec<Version> {
    let current = latest.milestone();
    open.iter().copied().filter(|v| *v < current).collect()
}

/// A closed issue, as the milestones read it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Closed {
    pub number: u64,
    pub title: String,
    /// GitHub's issue type, when it has one.
    pub issue_type: Option<String>,
    /// Closed as completed, not as not planned.
    pub completed: bool,
    pub is_epic: bool,
    /// A milestone already holds it.
    pub in_milestone: bool,
    /// When it closed, seconds since the epoch.
    pub closed_at: i64,
}

/// The closed issues that join the current milestone on their own: a Bug or
/// a Task, closed as completed after `since`, that no milestone holds. An
/// issue without a type is read by its title, as the fields read it
/// (`crate::fields::type_of`). Features and epics wait for a person.
pub fn joins(closed: &[Closed], since: i64) -> Vec<u64> {
    closed
        .iter()
        .filter(|c| c.completed && !c.is_epic && !c.in_milestone && c.closed_at >= since)
        .filter(|c| {
            let kind = c
                .issue_type
                .as_deref()
                .unwrap_or_else(|| crate::fields::type_of(&c.title, false, &[]));
            kind == "Bug" || kind == "Task"
        })
        .map(|c| c.number)
        .collect()
}

/// The mark in a release setting's pattern that stands for the version.
pub const MARK: &str = "{version}";

/// `files`, (path, text), with the version in each set to `version`. In each
/// file exactly one line must be `pattern` with a version `X.Y.Z` in place
/// of [`MARK`]; a file with none or with more is refused, by its path, and
/// nothing is changed (AGENTS.md rule 2). Lines keep their endings.
pub fn bump(
    files: &[(String, String)],
    pattern: &str,
    version: &str,
) -> Result<Vec<(String, String)>, String> {
    if Version::parse(version).is_none() || version.starts_with('v') {
        return Err(format!("{version:?} is not a version X.Y.Z"));
    }
    let Some((before, after)) = pattern.split_once(MARK) else {
        return Err(format!("the pattern {pattern:?} has no {MARK}"));
    };
    if after.contains(MARK) || pattern.contains('\n') {
        return Err(format!(
            "the pattern {pattern:?} is not one line with one {MARK}"
        ));
    }
    let matches = |line: &str| -> bool {
        let line = line.strip_suffix('\n').unwrap_or(line);
        let line = line.strip_suffix('\r').unwrap_or(line);
        line.strip_prefix(before)
            .and_then(|rest| rest.strip_suffix(after))
            .is_some_and(|v| Version::parse(v).is_some() && !v.starts_with('v'))
    };
    let mut out = Vec::with_capacity(files.len());
    for (path, text) in files {
        let found = text.split_inclusive('\n').filter(|l| matches(l)).count();
        if found != 1 {
            return Err(format!(
                "{path}: {found} lines match the release pattern, not one"
            ));
        }
        let changed: String = text
            .split_inclusive('\n')
            .map(|l| {
                if !matches(l) {
                    return l.to_owned();
                }
                let end = &l[l.trim_end_matches(['\r', '\n']).len()..];
                format!("{before}{version}{after}{end}")
            })
            .collect();
        out.push((path.clone(), changed));
    }
    Ok(out)
}
