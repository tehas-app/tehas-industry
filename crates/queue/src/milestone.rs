//! Milestones: named minor releases (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "Milestones", and
//! `docs/specs/2026-11-12-release-target.md`). Industry keeps three open
//! milestones: current, next and the backlog ([`to_make`],
//! `crate::release::slots`). It never makes, proposes or renames to a
//! major: a person designs one.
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

/// A digit run with no leading zero, parsed; None for anything else.
fn digits_no_lead(p: &str) -> Option<u64> {
    if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || (p.len() > 1 && p.starts_with('0'))
    {
        return None;
    }
    p.parse().ok()
}

impl Version {
    /// `X.Y.Z` or `vX.Y.Z`, nothing else.
    pub fn parse(s: &str) -> Option<Version> {
        let mut parts = s.strip_prefix('v').unwrap_or(s).split('.');
        let v = Version {
            major: digits_no_lead(parts.next()?)?,
            minor: digits_no_lead(parts.next()?)?,
            patch: digits_no_lead(parts.next()?)?,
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

/// A prerelease's stage, in the order they come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PreStage {
    Alpha,
    Beta,
    Rc,
}

impl PreStage {
    fn word(self) -> &'static str {
        match self {
            PreStage::Alpha => "alpha",
            PreStage::Beta => "beta",
            PreStage::Rc => "rc",
        }
    }
}

/// A release tag: `vX.Y.Z`, or a prerelease of it,
/// `vX.Y.Z-(alpha|beta|rc).N`. Only a final one is ever a [`Version`]
/// industry tags or bumps to; a prerelease only says which minor is under
/// way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tag {
    pub version: Version,
    /// The stage and its number; None for a final release.
    pub pre: Option<(PreStage, u64)>,
}

impl Tag {
    /// `X.Y.Z`, `X.Y.Z-beta.N` and the like, with or without the `v`.
    /// Nothing else: `1.0.0-beta`, `1.0.0-dev.1` and `1.0.0+build` are not
    /// releases.
    pub fn parse(s: &str) -> Option<Tag> {
        let Some((head, pre)) = s.split_once('-') else {
            return Version::parse(s).map(|version| Tag { version, pre: None });
        };
        let version = Version::parse(head)?;
        let (stage, n) = pre.split_once('.')?;
        let stage = [PreStage::Alpha, PreStage::Beta, PreStage::Rc]
            .into_iter()
            .find(|st| st.word() == stage)?;
        let n = digits_no_lead(n)?;
        Some(Tag {
            version,
            pre: Some((stage, n)),
        })
    }
}

impl Ord for Tag {
    /// By version; a final release after every prerelease of itself.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let key = |t: &Tag| (t.version, t.pre.is_none(), t.pre);
        key(self).cmp(&key(other))
    }
}

impl PartialOrd for Tag {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Tag {
    /// `1.0.0-beta.9`, without the `v`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.version)?;
        if let Some((stage, n)) = self.pre {
            write!(f, "-{}.{n}", stage.word())?;
        }
        Ok(())
    }
}

/// A release tag as tehas names its tags: [`Tag::parse`]'s shape with the
/// `v`, `vX.Y.Z` or `vX.Y.Z-(alpha|beta|rc).N`. None for anything else.
pub fn release_tag(s: &str) -> Option<Tag> {
    s.starts_with('v').then(|| Tag::parse(s)).flatten()
}

/// The newest final release among `tags`, as it is written there: by
/// [`Tag`]'s order, wanting the `v` ([`release_tag`]). A prerelease, or a
/// tag of any other shape, is not one.
pub fn newest_final<'a>(tags: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    tags.into_iter()
        .filter_map(|t| release_tag(t).filter(|g| g.pre.is_none()).map(|g| (g, t)))
        .max()
        .map(|(_, t)| t)
}

/// The first `vX.Y.Z` in `text`, as it is written there and as its
/// [`Version`]: a `v` and the three numbers after it, whatever comes before
/// or after them, so `v1.2.3-rc.1` and `v1.2.3.4` give `v1.2.3`. A number
/// with a leading zero is no version.
pub fn version_in(text: &str) -> Option<(&str, Version)> {
    text.match_indices('v').find_map(|(i, _)| {
        let rest = &text[i + 1..];
        let run = rest
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .map_or(rest, |end| &rest[..end]);
        let len = run.split('.').take(3).map(str::len).sum::<usize>() + 2;
        let written = text.get(i..i + 1 + len)?;
        Version::parse(written).map(|v| (written, v))
    })
}

/// A release tag as a factory's settings name one: `vX.Y.Z`, with an
/// optional `-pre.release` part. It wants the `v`, and takes any pre-release
/// words, where [`Tag::parse`] takes only alpha, beta and rc.
pub fn is_tag(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('v') else {
        return false;
    };
    let (version, pre) = match rest.split_once('-') {
        Some((v, p)) => (v, Some(p)),
        None => (rest, None),
    };
    let numbers: Vec<&str> = version.split('.').collect();
    numbers.len() == 3
        && numbers
            .iter()
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        && pre.is_none_or(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        })
}

/// Where a project's releases stand, from its highest release tag
/// ([`standing`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Standing {
    /// No release tag yet: the work goes toward 0.1, and no milestone is
    /// live.
    #[default]
    Untagged,
    /// The highest tag is a prerelease of this version: its minor is the
    /// milestone under way, and the version itself is not out yet.
    Pre(Version),
    /// The highest tag is this final release.
    Released(Version),
}

impl Standing {
    /// What the milestone rules read as the latest release: a prerelease's
    /// own `X.Y.Z`, and 0.0.0 before any tag, so that 0.1 is the first
    /// milestone after it.
    pub fn base(self) -> Version {
        match self {
            Standing::Untagged => Version {
                major: 0,
                minor: 0,
                patch: 0,
            },
            Standing::Pre(v) | Standing::Released(v) => v,
        }
    }

    /// The milestone that takes the fixes, industry's current one: the
    /// latest tag's minor. None before any tag.
    pub fn live(self) -> Option<Version> {
        match self {
            Standing::Untagged => None,
            Standing::Pre(v) | Standing::Released(v) => Some(v.milestone()),
        }
    }

    /// What a patch press releases from the live milestone: the next patch
    /// of a final release, and the final release of a prerelease, so
    /// 1.0.0-beta.9 is followed by 1.0.0. None before any tag: the first
    /// release is the next milestone's, 0.1.0.
    pub fn patch(self) -> Option<Version> {
        match self {
            Standing::Untagged => None,
            Standing::Pre(v) => Some(v),
            Standing::Released(v) => Some(v.next_patch()),
        }
    }
}

/// Where the project's releases stand: its highest release tag, a final
/// one after its own prereleases. Tags of any other shape are not releases.
pub fn standing(tags: &[String]) -> Standing {
    match tags.iter().filter_map(|t| Tag::parse(t)).max() {
        None => Standing::Untagged,
        Some(Tag { version, pre: None }) => Standing::Released(version),
        Some(Tag { version, .. }) => Standing::Pre(version),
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

/// Whether an open milestone of industry's naming is industry's to keep,
/// given the latest release: not a major past it. A major is a person's to
/// decide and design, so industry leaves one alone, as it leaves any
/// milestone of the project's own, until a release of that major makes it
/// the current one.
pub fn owned(v: Version, latest: Version) -> bool {
    v.major <= latest.major
}

/// The milestones to make so there are three open: current, the latest
/// release's minor, which takes the patches; next, the minor worked toward;
/// and the backlog, the last open one. Each missing one after the last open
/// one is its next minor. Before any tag there is no current one, and the
/// two after 0.0 are 0.1, which the first release makes, and 0.2. A major
/// is never made, and one a person made is not counted ([`owned`]). An
/// extra milestone between next and the backlog is no slot, and nothing is
/// made or closed for it (`crate::release::extra`).
pub fn to_make(open: &[Version], latest: Standing) -> Vec<Version> {
    let mut made = Vec::new();
    if let Some(live) = latest.live()
        && !open.iter().any(|v| v.milestone() == live)
    {
        made.push(live);
    }
    let base = latest.base();
    let mut after: Vec<Version> = open
        .iter()
        .map(|v| v.milestone())
        .filter(|v| *v > base.milestone() && owned(*v, base))
        .collect();
    after.sort();
    after.dedup();
    let mut last = after.last().copied().unwrap_or(base.milestone());
    for _ in after.len()..2 {
        last = last.next_minor();
        made.push(last);
    }
    made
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

/// The version a milestone a person keeps by hand starts its title with:
/// `1.2`, `v1.2`, `1.2.3`, `v1.2.0` or a prerelease such as `1.3.0-rc.1`,
/// alone or before a space and anything, as in "1.2 Ripeä Ilves". `1.2` is
/// 1.2.0, and a prerelease ranks as its own `X.Y.Z`. None: the title starts
/// with no version.
pub fn hand_version(title: &str) -> Option<Version> {
    let head = title.split(' ').next()?;
    let bare = head.strip_prefix('v').unwrap_or(head);
    if bare.split('-').next()?.split('.').count() == 2 {
        return Version::parse(&format!("{bare}.0"));
    }
    Tag::parse(bare).map(|t| t.version)
}

/// The major that marks a milestone kept by hand with no version in its
/// title ([`hand_rank`]): past any real one, and small enough for a reader
/// in JavaScript to hold exactly.
pub const NO_VERSION: u64 = u32::MAX as u64;

/// A due date's day when there is none: after every real one.
const NO_DUE: u64 = u32::MAX as u64;

/// Where an open milestone a person keeps by hand ranks, in the shape of a
/// [`Version`] so the queue ranks both kinds of milestone by one key. A
/// title that starts with a version ranks by it ([`hand_version`]). One
/// with none ranks after all of them, by its due date (`due`, seconds since
/// the epoch; none after every date), then by its number:
/// `NO_VERSION.<day due>.<number>`.
pub fn hand_rank(title: &str, due: Option<i64>, number: u64) -> Version {
    if let Some(v) = hand_version(title) {
        return v;
    }
    let day = due
        .and_then(|d| u64::try_from(d.div_euclid(86_400)).ok())
        .map_or(NO_DUE, |d| d.min(NO_DUE - 1));
    Version {
        major: NO_VERSION,
        minor: day,
        patch: number,
    }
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

/// The version the milestone rules read as the project's latest release
/// ([`Standing::base`]), None before any release tag. A prerelease counts
/// as its own `X.Y.Z`; it is never a version to tag or bump to.
pub fn latest(tags: &[String]) -> Option<Version> {
    let s = standing(tags);
    s.live().map(|_| s.base())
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
/// of [`MARK`] (or a prerelease `X.Y.Z-beta.N`, which the final replaces); a
/// file with none or with more is refused, by its path, and nothing is
/// changed (AGENTS.md rule 2). `version` itself is a final `X.Y.Z`. Lines
/// keep their endings.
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
            .is_some_and(|v| Tag::parse(v).is_some() && !v.starts_with('v'))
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
