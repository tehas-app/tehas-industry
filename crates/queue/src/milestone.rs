//! Milestones: named major and minor releases (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "Milestones").
//!
//! Pure (AGENTS.md rule 4): the caller reads the project's release tags and
//! its milestones from GitHub, and makes what these functions name.

use std::fmt;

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

/// FNV-1a, 64 bits: a stable hash, the same on every machine and release.
fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}
