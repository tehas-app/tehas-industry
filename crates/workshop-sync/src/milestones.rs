//! A managed factory's milestones (spec `docs/specs/2026-11-05-ticket-state.md`,
//! "Milestones"). When industry keeps them there are three open: current,
//! next and the backlog. Closed bugs and chores join the current one, a
//! person pulls epics in and presses for a release, which opens a
//! version-bump pull request as them, and once a person merges it, industry
//! tags the merge commit. When a person keeps them by hand, the pass only
//! reads them. The queue takes work in release order (spec
//! `docs/specs/2026-11-12-release-target.md`).
//!
//! With `[release] roll = "prepare"` a pass opens the bump of a finished
//! release on its own, as the App, and a person still merges it
//! ([`keep_with`], `queue::release::ready`).
//!
//! The names, versions and the bump are `queue::milestone`'s pure functions.
//! GitHub is reached through tehas's ports (I4 slice 19, `reach`): the
//! factory's [`Sites`], the pass as the factory's account and a press as
//! the person who pressed; what waits for a merge is in the store, so a
//! restart between a press and its merge still tags it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use queue::milestone::{self as ms, Standing, Version};
use queue::release::{self, Due, Facts};
use serde::{Deserialize, Serialize};
use tehas_ports::{Mergeable, NotMergeable, Overall, PersonKey, Site};

use crate::open_work::{OPEN_REUSE, QueueSite};
use crate::store::Store;

mod filling;
mod reach;

pub use filling::{Event, Filling, Left, Placed, Planned, Waiting, Why};
use reach::{BumpState, By, Failed, Reach};

/// Where a factory's milestones reach GitHub through tehas's ports: the
/// factory's queue site, which the pass reads and writes through as the
/// factory's account and the epics are read through as the queue reads
/// them; and the site a person's press goes through, the ticket pages' own
/// on the workshop's one `Program`, whose lender has their user tokens.
#[derive(Clone)]
pub struct Sites {
    pub queue: QueueSite,
    /// None: no one presses here (a pass's test).
    pub person: Option<Arc<dyn Site>>,
}

impl std::fmt::Debug for Sites {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sites(..)")
    }
}

/// A managed factory's part: its repository and its release settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub factory: String,
    pub repo: String,
    /// None: the factory shows no release buttons (AGENTS.md rule 2).
    pub release: Option<settings::Release>,
    /// Who keeps the milestones: industry, which keeps the three releases,
    /// rolls them on a minor release, places strays and refills the next
    /// release ([`keep_with`]); or a person by hand, when the pass only
    /// reads them. A factory with none has no pass.
    pub mode: settings::Milestones,
    /// The factory's control issue, `TEHAS_CONTROL_ISSUE`, which no release
    /// takes: an optional skip, read when the factory's `instance.env`
    /// still carries the line and never required. None places every stray.
    pub control: Option<u64>,
    /// The accounts the factory takes work from, whose text counts.
    pub allowed: BTreeSet<String>,
}

/// What the queue's last sync read, for the Obeya part of a pass: the
/// board is made from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lineup {
    pub order: queue::Order,
    pub view: queue::View,
    /// The open issues the caller found urgent (`queue::release::urgent`).
    pub urgent: BTreeSet<u64>,
    /// Issues no pass places in a release: a release's tracking issue, and
    /// an issue in an open milestone of the project's own. The control
    /// issue is added from [`Setup::control`].
    pub skip: BTreeSet<u64>,
    /// The sync could not tell whether the text of an epic counts, so the
    /// pass moves, sets and opens nothing.
    pub unknown: bool,
    /// When the sync that read `view` began, in seconds since the epoch.
    pub read_from: i64,
}

/// A refill a pass made: the next release's title and the tickets moved
/// into it, for the note Obeya puts in the chats about them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refilled {
    pub release: String,
    pub tickets: Vec<u64>,
    /// Those the filling did not place, each with why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<filling::Left>,
    /// Why nothing can be placed for now: a later pass tries again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck: Option<filling::Why>,
}

/// A GitHub milestone as the view reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    pub number: u64,
    pub title: String,
    pub open: bool,
    pub open_issues: u64,
    pub closed_issues: u64,
    /// Its due date, seconds since the epoch: how a milestone kept by hand
    /// with no version in its title ranks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<i64>,
}

/// An open epic: its milestone and its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Epic {
    pub number: u64,
    pub title: String,
    pub milestone: Option<u64>,
    pub parts: Vec<u64>,
}

/// A bump pull request as opened: its number, its head commit and where a
/// person opens it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opened {
    pub number: u64,
    pub head: Option<String>,
    pub url: Option<String>,
}

/// What a merge of a bump came to, when GitHub answered at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merge {
    Done,
    /// GitHub refused it, and why, in the person's words.
    Refused(String),
}

/// What kind of change a released issue is, for the changelog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    Bug,
    Chore,
    Feature,
    Other,
}

/// A closed issue a release holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub issue: u64,
    pub title: String,
    pub kind: Sort,
}

/// The kind of change an issue is: its GitHub issue type, else its title's
/// conventional-commit prefix, as the fields read it.
pub fn sort_of(issue_type: Option<&str>, title: &str) -> Sort {
    let t = issue_type.unwrap_or_else(|| queue::type_of(title, false, &[]));
    match t.to_ascii_lowercase().as_str() {
        "bug" => Sort::Bug,
        "task" | "chore" => Sort::Chore,
        "feature" | "epic" => Sort::Feature,
        _ => Sort::Other,
    }
}

/// One issue of a milestone as the release rules read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InRelease {
    pub issue: u64,
    pub title: String,
    pub kind: Sort,
    pub open: bool,
    /// Closed as completed.
    pub completed: bool,
    /// An open pull request that names it.
    pub open_pull: Option<u64>,
}

/// The default branch's head and the release files as they are there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    pub branch: String,
    pub sha: String,
    pub files: Vec<(String, String)>,
}

/// A bump pull request to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bump {
    pub branch: String,
    pub title: String,
    pub body: String,
    pub files: Vec<(String, String)>,
}

/// What kind of release a press made. A press makes a patch or a minor;
/// `Major` is read from the records of releases made before industry 1.0,
/// which no longer makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Patch,
    Minor,
    Major,
}

/// A release pressed for, whose pull request is not merged yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub version: String,
    pub kind: Kind,
    pub pull: u64,
    pub pressed_by: String,
    pub pressed_at: i64,
    /// The closed issues it releases.
    pub holds: Vec<u64>,
    /// The bump's head commit as it was opened: a release merges only that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// Where a person opens the bump.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// What it releases, for the changelog.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<Held>,
    /// Industry prepared it on its own (`[release] roll = "prepare"`), as
    /// [`INDUSTRY`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
}

/// Who `pressed_by` names when industry prepared a release on its own.
pub const INDUSTRY: &str = "industry";

/// An automatic bump a person closed unmerged: its version and what it
/// held. Industry does not prepare that release again until what it holds
/// changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Declined {
    pub version: String,
    pub kind: Kind,
    pub holds: Vec<u64>,
}

/// Why the last pass that read a release again did not roll it forward,
/// for Obeya: the kind, the version, when, and the sentence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    pub kind: Kind,
    pub version: String,
    pub at: i64,
    pub why: String,
}

/// A release made: who pressed, who merged, and what it tagged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    pub version: String,
    pub kind: Kind,
    pub pull: u64,
    pub pressed_by: String,
    pub merged_by: Option<String>,
    pub sha: String,
    pub tagged_at: i64,
    pub holds: Vec<u64>,
}

/// What the store keeps of a factory's releases.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Releases {
    /// When industry first kept this factory's milestones: closed issues
    /// before it are left where they are.
    pub since: Option<i64>,
    /// When the last pass that read the closed issues started. The next read
    /// starts there, less [`READ_MARGIN`], and not at `since`: GitHub's
    /// `since` is a time of last change, so a read from the first pass would
    /// grow with every issue closed after it, placed ones included, until it
    /// is more pages than a read takes.
    #[serde(default)]
    pub read_from: Option<i64>,
    pub pending: Option<Pending>,
    pub done: Vec<Done>,
    /// Each issue a person put in a milestone through Obeya, with that
    /// milestone's number: the refill leaves a next release alone while it
    /// holds a ticket a person chose for it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub chosen: BTreeMap<u64, u64>,
    /// The release, `X.Y.0`, whose roll and refill a pass handled last:
    /// each completed release is refilled once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refilled: Option<String>,
    /// The filling of the next release that is under way, or the last one. A version
    /// before this field passes over it: after a way back to one, the rest of a filling is
    /// not placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filling: Option<Filling>,
    /// The tickets of the backlog that a person took out of a release, as their histories
    /// said when they were read last. Only a person's move changes that, and one that is
    /// not in the backlog any more is forgotten, so none is read again in every pass.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stays: BTreeMap<u64, filling::Why>,
    /// The tickets of the backlog that an applied plan of Auto release moved there: free
    /// for every release but the one that was planned.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub planned: BTreeMap<u64, filling::Planned>,
    /// The strays that the code host would not move, each with when it was tried last: the
    /// others go before them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub refused_strays: BTreeMap<u64, i64>,
    /// What is to be told of fillings, until a pass that went through hands it out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsaid: Vec<Refilled>,
    /// When a pass last made, opened or retitled a milestone. A
    /// sync that began before it read the old ones, so strays and the
    /// refill wait for a later one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots_at: Option<i64>,
    /// The automatic bump a person closed last without merging it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declined: Option<Declined>,
    /// What the last pass that read a release again found against rolling
    /// it, one a kind at most.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checked: Vec<Checked>,
    /// Open issues of a minor merged on GitHub that its bump did not hold:
    /// a pass moves them on to the new next release.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carry: Vec<u64>,
    /// The sentence about a pending release that was dropped, until a pass
    /// that went through hands it to the chat ([`View::dropped`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped: Option<String>,
}

/// How far before the last read the next one starts, in seconds: room for
/// a clock that is not GitHub's and for a change GitHub records late.
pub const READ_MARGIN: i64 = 3600;

/// The tickets a milestone may hold for closed ones still to join it: short
/// of what its own read takes (`reach::TICKETS_MAX`), past which every pass
/// would fail.
const JOINED_MAX: u64 = 900;

/// The most releases the store remembers.
const DONE_MAX: usize = 50;

/// One milestone as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Shown {
    pub number: u64,
    pub title: String,
    /// "0.9". A milestone kept by hand with no version in its title: "".
    pub version: String,
    pub open_issues: u64,
    pub closed_issues: u64,
    pub epics: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    pub number: u64,
    pub title: String,
}

/// The buttons the page draws, each with the version it makes. None: no
/// such button.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Buttons {
    pub patch: Option<String>,
    pub minor: Option<String>,
}

/// The Milestones view.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct View {
    pub repo: String,
    /// The highest release tag without its `v`, a prerelease such as
    /// "1.0.0-beta.9" included; None before the project's first one.
    pub latest: Option<String>,
    /// The project releases prereleases itself, so it makes its own
    /// releases: the milestones follow its tags, and no release press is
    /// offered.
    pub own_releases: bool,
    /// A person keeps the milestones by hand: industry only reads them, and
    /// no press is offered.
    pub hand: bool,
    pub current: Option<Shown>,
    pub next: Option<Shown>,
    /// The other open milestones that count, in the order the queue takes
    /// them, the backlog not among them. Kept by industry: those between
    /// next and the backlog, which are no slot and which industry leaves
    /// alone. Kept by hand: every one after next.
    pub later: Vec<Shown>,
    /// The last open milestone, where work no person placed waits. Only
    /// when industry keeps the milestones.
    pub backlog: Option<Shown>,
    /// The title of the milestone the factory works toward: the earliest
    /// open one with open issues.
    pub target: Option<String>,
    /// Open epics in no shown milestone.
    pub epics: Vec<Row>,
    /// What a patch would release now.
    pub patch_holds: Vec<Row>,
    pub pending: Option<Pending>,
    pub buttons: Buttons,
    /// The pending bump pull request as the pass read it last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bump: Option<BumpRead>,
    /// The sentence for the chat about a pending release that was dropped,
    /// since its pull request is not the bump industry opened.
    #[serde(skip)]
    pub dropped: Option<String>,
    /// What the last filling of the next release left in the backlog.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<LeftOut>,
}

/// A ticket that a filling left where it is, and why in a clause.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LeftOut {
    pub issue: u64,
    pub why: String,
}

/// A pending bump pull request as a pass read it: whether it can merge
/// (`Mergeable`) and what its checks add up to, read through tehas's ports;
/// on the page as 1.x's `mergeable` and `mergeable_state`, our own words
/// for them now ([`bump_words`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BumpRead {
    pub number: u64,
    pub open: bool,
    pub head: Option<String>,
    pub mergeable: Option<bool>,
    pub mergeable_state: Option<String>,
    /// Whether it can merge now, as the code host says.
    #[serde(skip)]
    pub merge: Mergeable,
    /// What its checks add up to; None when they did not read.
    #[serde(skip)]
    pub checks: Option<Overall>,
}

impl BumpRead {
    /// The read of bump `number`: its state, and its checks as they read.
    fn of(number: u64, p: &BumpState, checks: Option<Overall>) -> BumpRead {
        let (mergeable, state) = bump_words(p.merge, checks);
        BumpRead {
            number,
            open: p.open,
            head: Some(p.head.clone()),
            mergeable,
            mergeable_state: Some(state.to_owned()),
            merge: p.merge,
            checks,
        }
    }
}

/// The page's words for whether a bump can merge, 1.x's `mergeable` and
/// `mergeable_state`, from the code host's `Mergeable` and the checks:
/// `clean` only for a bump that can merge with its checks passed or none;
/// `unstable` while its checks have not passed; `dirty` (and not
/// mergeable) for a conflict; `behind`, `draft` and `blocked` for those
/// reasons; `unknown`, mergeable not known, for anything else, checks
/// that did not read among it. GitHub's `has_hooks`, which the port's
/// `Mergeable::Yes` holds with `clean` and `unstable`, is `clean` or
/// `unstable` by its checks: the port carries no word for it (a written
/// departure, coding-standard plan I4). Pure, so each word is pinned by a
/// test.
pub fn bump_words(merge: Mergeable, checks: Option<Overall>) -> (Option<bool>, &'static str) {
    match merge {
        Mergeable::Yes => match checks {
            Some(Overall::Pass | Overall::None) => (Some(true), "clean"),
            Some(Overall::Fail | Overall::Pending | Overall::Unknown) => (Some(true), "unstable"),
            None => (Some(true), "unknown"),
        },
        Mergeable::No(NotMergeable::Conflict) => (Some(false), "dirty"),
        Mergeable::No(NotMergeable::Behind) => (Some(true), "behind"),
        Mergeable::No(NotMergeable::Draft) => (Some(true), "draft"),
        Mergeable::No(NotMergeable::Blocked | NotMergeable::ReviewWanted) => {
            (Some(true), "blocked")
        }
        Mergeable::No(NotMergeable::ChecksFailing) => (Some(true), "unstable"),
        Mergeable::No(_) | Mergeable::Unknown => (None, "unknown"),
    }
}

/// The open milestones of industry's own naming that are industry's, by
/// version: a major a person made is not (`queue::milestone::owned`).
fn open_named(all: &[Milestone], latest: Version) -> Vec<(Version, &Milestone)> {
    let mut out: Vec<(Version, &Milestone)> = all
        .iter()
        .filter(|m| m.open)
        .filter_map(|m| ms::parse_title(&m.title).map(|(v, _)| (v, m)))
        .filter(|(v, _)| ms::owned(*v, latest))
        .collect();
    out.sort_by_key(|(v, _)| *v);
    out
}

/// The open milestones a person keeps by hand, in the order the queue
/// takes them (`queue::milestone::hand_rank`).
fn open_hand(all: &[Milestone]) -> Vec<(Version, &Milestone)> {
    let mut out: Vec<(Version, &Milestone)> = all
        .iter()
        .filter(|m| m.open)
        .map(|m| (ms::hand_rank(&m.title, m.due, m.number), m))
        .collect();
    out.sort_by_key(|(v, m)| (*v, m.number));
    out
}

/// The open milestones that count for `mode`, in the queue's order.
fn open_of(
    all: &[Milestone],
    mode: settings::Milestones,
    latest: Version,
) -> Vec<(Version, &Milestone)> {
    match mode {
        settings::Milestones::Hand => open_hand(all),
        settings::Milestones::Industry => open_named(all, latest),
        settings::Milestones::None => Vec::new(),
    }
}

/// The current and the next milestone among `all`, given where the
/// releases stand. Before any release tag there is no current one, and the
/// next is the first after 0.0.
fn current_and_next(
    all: &[Milestone],
    mode: settings::Milestones,
    latest: Standing,
) -> (Option<&Milestone>, Option<(Version, &Milestone)>) {
    let open = open_of(all, mode, latest.base());
    let current = latest
        .live()
        .and_then(|live| open.iter().find(|(v, _)| *v == live))
        .map(|(_, m)| *m);
    let base = latest.base().milestone();
    let next = open
        .into_iter()
        .find(|(v, m)| *v > base && current.is_none_or(|c| c.number != m.number));
    (current, next)
}

fn short(v: Version) -> String {
    if v.major == ms::NO_VERSION {
        return String::new();
    }
    format!("{}.{}", v.major, v.minor)
}

/// The view from what was read: pure, so the page's buttons are tested
/// without GitHub.
pub fn view(
    setup: &Setup,
    all: &[Milestone],
    tags: &[String],
    epics: &[Epic],
    patch_holds: Vec<Row>,
    pending: Option<Pending>,
) -> View {
    let hand = setup.mode == settings::Milestones::Hand;
    let mut out = View {
        repo: setup.repo.clone(),
        pending: pending.clone(),
        patch_holds,
        hand,
        ..View::default()
    };
    let standing = ms::standing(tags);
    out.latest = tags
        .iter()
        .filter_map(|t| ms::Tag::parse(t))
        .max()
        .map(|t| t.to_string());
    let latest = standing.base();
    let (current, next) = current_and_next(all, setup.mode, standing);
    let shown = |m: &Milestone, v: Version| Shown {
        number: m.number,
        title: m.title.clone(),
        version: short(v),
        open_issues: m.open_issues,
        closed_issues: m.closed_issues,
        epics: epics
            .iter()
            .filter(|e| e.milestone == Some(m.number))
            .map(|e| Row {
                number: e.number,
                title: e.title.clone(),
            })
            .collect(),
    };
    out.current = current.map(|m| shown(m, latest.milestone()));
    out.next = next.map(|(v, m)| shown(m, v));
    let open = open_of(all, setup.mode, latest);
    let versions: Vec<Version> = open.iter().map(|(v, _)| *v).collect();
    let backlog = (!hand)
        .then(|| release::slots(&versions, latest))
        .flatten()
        .map(|s| s.backlog);
    for (v, m) in &open {
        let slot = current.is_some_and(|c| c.number == m.number)
            || next.is_some_and(|(_, n)| n.number == m.number);
        if slot || (!hand && next.is_none_or(|(n, _)| *v <= n)) {
            continue;
        }
        if Some(*v) == backlog {
            out.backlog = Some(shown(m, *v));
        } else {
            out.later.push(shown(m, *v));
        }
    }
    out.target = out
        .current
        .iter()
        .chain(out.next.iter())
        .chain(out.later.iter())
        .chain(out.backlog.iter())
        .find(|m| m.open_issues > 0)
        .map(|m| m.title.clone());
    let held: Vec<u64> = out
        .current
        .iter()
        .chain(out.next.iter())
        .chain(out.later.iter())
        .chain(out.backlog.iter())
        .map(|m| m.number)
        .collect();
    out.epics = epics
        .iter()
        .filter(|e| e.milestone.is_none_or(|m| !held.contains(&m)))
        .map(|e| Row {
            number: e.number,
            title: e.title.clone(),
        })
        .collect();
    // A project that tags its own prereleases releases through its own
    // workflow, which may refuse a tag the App pushes: industry tags
    // nothing for it.
    out.own_releases = matches!(standing, Standing::Pre(_));
    if setup.release.is_some() && pending.is_none() && !out.own_releases && !hand {
        if current.is_some() {
            out.buttons.patch = standing.patch().map(|v| v.to_string());
        }
        if let Some((v, _)) = next {
            out.buttons.minor = Some(v.to_string());
        }
    }
    out
}

/// Where a pass keeps the titles of a factory's extra milestones, one a
/// line, under the workshop's state: `<state>/milestones/<factory>.extra`.
/// `industry doctor` reads it in the workshop's container
/// (`service_containers::workshop::MILESTONES_EXTRA`).
pub fn extra_path(state: &std::path::Path, factory: &str) -> std::path::PathBuf {
    state.join("milestones").join(format!("{factory}.extra"))
}

/// What the extra-milestones file should hold: the later titles one a line
/// when industry keeps the milestones, empty when it does not. The pure
/// half of [`write_extra`].
fn extra_text(mode: settings::Milestones, view: &View) -> String {
    if mode == settings::Milestones::Industry {
        view.later
            .iter()
            .map(|m| format!("{}\n", m.title))
            .collect()
    } else {
        String::new()
    }
}

/// The keep-or-write verdict: Some with the text the file has to be moved
/// into place with, None when it holds that text already. `current` is what
/// the file holds, or None when it did not read: an unreadable file is
/// rewritten, as a missing one always was. The pure half of [`write_extra`].
fn extra_new(current: Option<&str>, text: &str) -> Option<String> {
    (current != Some(text)).then(|| text.to_owned())
}

/// Keeps the titles of the extra milestones `view` shows, when industry
/// keeps them: open industry milestones between next and the backlog,
/// which are no slot. Empty when there are none. Written only when it
/// changes. The io half of the keeping: [`extra_text`] and [`extra_new`]
/// decide, and a whole new file is moved in through a temporary beside it.
pub fn write_extra(state: &std::path::Path, setup: &Setup, view: &View) -> Result<(), String> {
    let path = extra_path(state, &setup.factory);
    let Some(text) = extra_new(
        std::fs::read_to_string(&path).ok().as_deref(),
        &extra_text(setup.mode, view),
    ) else {
        return Ok(());
    };
    let dir = path.parent().unwrap_or(state);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = dir.join(format!(".{}.extra.new", setup.factory));
    std::fs::write(&tmp, &text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The view as the factory's dashboard shows it in its dock, to anyone who
/// can see the dashboard: what the releases hold and how far each is, and no
/// press, pending release or login (spec
/// `docs/specs/2026-11-12-release-target.md`, "On the factory's dashboard").
pub fn public(v: &View) -> View {
    // Written down whole, so that a new field is looked at before anybody gets
    // it.
    let issues = |all: &[Row]| -> Vec<Row> {
        let one = |i: &Row| Row {
            number: i.number,
            title: i.title.clone(),
        };
        all.iter().map(one).collect()
    };
    let shown = |m: &Shown| Shown {
        number: m.number,
        title: m.title.clone(),
        version: m.version.clone(),
        open_issues: m.open_issues,
        closed_issues: m.closed_issues,
        epics: issues(&m.epics),
    };
    View {
        repo: v.repo.clone(),
        latest: v.latest.clone(),
        own_releases: v.own_releases,
        hand: v.hand,
        current: v.current.as_ref().map(shown),
        next: v.next.as_ref().map(shown),
        later: v.later.iter().map(shown).collect(),
        backlog: v.backlog.as_ref().map(shown),
        target: v.target.clone(),
        epics: issues(&v.epics),
        patch_holds: issues(&v.patch_holds),
        pending: None,
        buttons: Buttons::default(),
        bump: None,
        dropped: None,
        // It names accounts.
        left_out: Vec::new(),
    }
}

/// A press on the Milestones view.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub enum Press {
    /// Pull an epic and its parts into an open milestone, or move them from
    /// one to another.
    Pull { epic: u64, into: Target },
    /// Close an extra milestone between next and the backlog that holds no
    /// issues: one from before industry kept three, which it leaves alone.
    Drop { milestone: u64 },
    /// Release a patch of the current milestone. `version` is the one the
    /// person was shown, in full.
    Patch {
        #[serde(default)]
        version: Option<String>,
    },
    /// Release the next milestone, a minor.
    Release {
        #[serde(default)]
        version: Option<String>,
    },
}

impl Press {
    fn releases(&self) -> bool {
        matches!(self, Press::Patch { .. } | Press::Release { .. })
    }

    /// Whether it releases and names no version the person was shown.
    pub fn names_no_version(&self) -> bool {
        matches!(
            self,
            Press::Patch { version: None } | Press::Release { version: None }
        )
    }
}

/// Whether the version the person was `shown` is `now`, or else the start of
/// the sentence that says it is not. A press that names none is not held to it.
fn same_version(shown: Option<&str>, now: &str) -> Result<(), String> {
    let Some(shown) = shown else { return Ok(()) };
    let shown = Version::parse(shown).map(|v| v.to_string());
    if shown.as_deref() == Some(now) {
        return Ok(());
    }
    // Said back only when it is a version, never as a text of any kind.
    let shown = shown.as_deref().unwrap_or("another version");
    Err(format!("The page showed {shown}"))
}

/// Where a pull goes: `"current"`, `"next"`, or `{"milestone": 7}`, any
/// open one of industry's by its number, the backlog included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Current,
    Next,
    Milestone(u64),
}

/// Why a press was refused: a plain message for the person, and whether it
/// is their request's fault or GitHub's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The press does not fit the state: 409.
    Conflict(String),
    /// The page showed another version than the one that is next: 409, in
    /// words for the person.
    Outdated(String),
    /// Refused as a conflict is, and the prepared bump was closed: 409.
    Closed(String),
    /// GitHub or the store failed: 502.
    Failed(String),
    /// GitHub no longer takes the person's sign-in (`Outcome::SignedOut` of a
    /// call made as them): their sessions end, 401. What was said is for the
    /// log. The App's own refusal is a `Failed`.
    SignedOut(String),
    /// The press may be done in part, or whole: 502. `signed_out` when the
    /// person's sign-in ended on the way, which ends their sessions too.
    Begun { why: String, signed_out: bool },
}

/// Whether a press that came to `done` leaves something for the next pass to
/// see: one that was refused leaves nothing. One whose page showed another
/// version tells that the pass's own read is behind, so it reads again.
pub fn wants_a_pass<T>(done: &Result<T, Refused>) -> bool {
    matches!(
        done,
        Ok(_) | Err(Refused::Outdated(_) | Refused::Closed(_) | Refused::Begun { .. })
    )
}

/// What a write of a press failed on, `before` when an earlier one of the
/// same press was made.
fn stopped(f: Failed, before: bool) -> Refused {
    if !before && !f.may_be_done() {
        return failed(f);
    }
    Refused::Begun {
        signed_out: f.signed_out,
        why: f.said,
    }
}

/// A store's failure, or GitHub's in our words.
fn failed(e: impl Into<Fault>) -> Refused {
    match e.into() {
        Fault::Store(e) => Refused::Failed(e),
        Fault::Port(f) if f.signed_out => Refused::SignedOut(f.said),
        Fault::Port(f) => Refused::Failed(f.said),
    }
}

/// What a press failed on: the store, or a read or write of GitHub.
enum Fault {
    Store(String),
    Port(Failed),
}

impl From<String> for Fault {
    fn from(e: String) -> Fault {
        Fault::Store(e)
    }
}

impl From<Failed> for Fault {
    fn from(f: Failed) -> Fault {
        Fault::Port(f)
    }
}

fn conflict(s: impl Into<String>) -> Refused {
    Refused::Conflict(s.into())
}

/// The branch the version bump to `version` is opened from.
fn bump_branch(version: Version) -> String {
    format!("release-{}", version.tag())
}

/// The version of `p`, when its pull request `pull` is that version's own
/// bump, the one industry opened: from the bump's branch, in the repository
/// itself, into its default branch. Else the sentence for the chat, which
/// says why not and what a person can do next.
fn our_bump(p: &Pending, pull: &BumpState) -> Result<Version, String> {
    let version = Version::parse(&p.version);
    let why = match version {
        None => "its version does not read".to_owned(),
        Some(_) if pull.from_fork => "it comes from a fork".to_owned(),
        Some(v) if pull.branch != bump_branch(v) => {
            format!("its branch is not {}", bump_branch(v))
        }
        Some(_) if !pull.into_default => "it does not go into the default branch".to_owned(),
        Some(v) => return Ok(v),
    };
    let release = version.map_or_else(
        || "The pending release".to_owned(),
        |v| format!("The pending release {v}"),
    );
    Err(format!(
        "{release} is dropped, and industry merges and tags nothing for it: pull request #{} \
         is not the version bump that industry opened, because {why}. Tag the release by hand, or \
         close the pull request and prepare the release again.",
        p.pull
    ))
}

/// One pass over a managed factory: [`keep_with`]'s with no lineup, so
/// strays and the refill wait. `now` is seconds since the epoch.
pub async fn keep(sites: &Sites, setup: &Setup, store: &Store, now: i64) -> Result<View, String> {
    keep_with(sites, setup, store, now, None)
        .await
        .map(|(v, _)| v)
}

/// One pass over a managed factory: tags a merged release, or drops one
/// whose pull request is not the bump industry opened ([`our_bump`],
/// [`View::dropped`]), and gives the view. When industry keeps the
/// milestones (the same for every such factory, Obeya on or not), also: the milestones the latest release left
/// behind closed; after a minor release, the backlog rolled one minor up
/// under its name and a fresh next made (`queue::release::roll`); current,
/// next and the backlog made when missing (`queue::milestone::to_make`);
/// closed bugs and chores put in current; every open ticket in no release
/// placed (`queue::release::strays`); and the empty next refilled from the
/// backlog once per release (`queue::release::refill`). All written as the
/// App. A milestone industry does not own, and an extra one between next
/// and the backlog, is left alone. Strays and the refill need `lineup`,
/// read by a sync that began after the milestones last changed; without
/// one they wait. Gives the view and what is to be told of a refill.
pub async fn keep_with(
    sites: &Sites,
    setup: &Setup,
    store: &Store,
    now: i64,
    lineup: Option<&Lineup>,
) -> Result<(View, Vec<Refilled>), String> {
    let gh = &Reach::pass(sites);
    let factory = setup.factory.as_str();
    // A press may write the releases while this pass waits on GitHub, so
    // each write below changes only its own field of them as they are then,
    // never a copy read earlier.
    let since = store.update_releases(factory, |r| Ok(*r.since.get_or_insert(now)))?;
    let kept = store.releases(factory)?;
    let mut tags = gh.tags().await?;
    // The pending bump as read here, for whether a person may release it:
    // its state and, while it is open, its checks (1.x's `unstable`).
    let mut read = None;
    if let Some(p) = kept.pending.clone() {
        let pull = gh.change(p.pull).await?;
        let ours = our_bump(&p, &pull);
        if let Err(why) = &ours {
            store.update_releases(factory, |r| {
                if r.pending.as_ref() == Some(&p) {
                    r.pending = None;
                    r.dropped = Some(why.clone());
                }
                Ok(())
            })?;
        } else if pull.open {
            let checks = gh.checks(&pull.head).await.ok();
            read = Some(BumpRead::of(p.pull, &pull, checks));
        }
        if let Ok(v) = ours
            && pull.merged
        {
            let sha = pull
                .merge_sha
                .clone()
                .ok_or_else(|| format!("pull request #{} is merged without a commit", p.pull))?;
            gh.tag(&v.tag(), &sha).await?;
            tags.push(v.tag());
            // A ticket that came into an automatic minor after its bump was
            // prepared is not in it: it moves on to the new next release. A
            // person's bump is released as it always was.
            let carry = if p.kind == Kind::Minor && p.auto {
                gained(gh, &gh.milestones().await?, &p).await?
            } else {
                Vec::new()
            };
            let done = Done {
                version: p.version.clone(),
                kind: p.kind,
                pull: p.pull,
                pressed_by: p.pressed_by.clone(),
                merged_by: pull.merged_by,
                sha,
                tagged_at: now,
                holds: p.holds.clone(),
            };
            store.update_releases(factory, |r| {
                // Another pass may have recorded it already.
                if r.pending.as_ref() == Some(&p) {
                    r.done.push(done);
                    let over = r.done.len().saturating_sub(DONE_MAX);
                    r.done.drain(..over);
                    r.pending = None;
                    r.declined = None;
                    r.checked.clear();
                    for n in &carry {
                        if !r.carry.contains(n) {
                            r.carry.push(*n);
                        }
                    }
                }
                Ok(())
            })?;
        } else if ours.is_ok()
            && !pull.open
            // A Release press that closes a bump holds the lock: its close
            // is no person's decline, so it is left to the press.
            && let Some(_pressing) = store.pressing(factory)
        {
            // Closed without a merge: the press is over, and nothing is
            // tagged. An automatic bump a person closed is declined.
            store.update_releases(factory, |r| {
                if r.pending.as_ref() == Some(&p) {
                    r.pending = None;
                    if p.auto {
                        r.declined = Some(Declined {
                            version: p.version.clone(),
                            kind: p.kind,
                            holds: p.holds.clone(),
                        });
                    }
                }
                Ok(())
            })?;
        }
    }
    // Kept by hand from now on: nothing goes on by itself months later.
    if setup.mode != settings::Milestones::Industry && kept.filling.is_some() {
        store.update_releases(factory, |r| {
            r.filling = None;
            Ok(())
        })?;
    }
    let mut all = gh.milestones().await?;
    // Before any release tag the milestones still start, from 0.1
    // (`ms::Standing::Untagged`).
    let standing = ms::standing(&tags);
    let mut unknown = lineup.is_some_and(|l| l.unknown);
    let mut joined = None;
    if setup.mode == settings::Milestones::Industry && !unknown {
        let from = kept
            .read_from
            .map_or(since, |r| r.saturating_sub(READ_MARGIN).max(since));
        joined = gh.joined((from, since, now), &setup.allowed).await?;
        unknown = joined.is_none();
    }
    // Kept by hand, the pass only reads: industry never makes, retitles or
    // closes a milestone of a person's, nor puts an issue in one.
    if let Some((joins, read_from)) = joined {
        let latest = standing.base();
        let open: Vec<Version> = open_named(&all, latest)
            .into_iter()
            .map(|(v, _)| v)
            .collect();
        for v in ms::to_close(&open, latest) {
            if let Some((_, m)) = open_named(&all, latest).into_iter().find(|(o, _)| *o == v) {
                gh.edit(&By::App, m.number, None, Some(false)).await?;
            }
        }
        let mut still: Vec<Version> = open
            .into_iter()
            .filter(|v| *v >= latest.milestone())
            .collect();
        // Every title so far, the ones this pass makes included, so the
        // next and the current one never share a word.
        let mut titles: Vec<String> = all.iter().map(|m| m.title.clone()).collect();
        let handled = kept.refilled.as_deref().and_then(Version::parse);
        let due = release::due(handled, latest);
        let mut moved = false;
        if due == Due::Released
            && let Some(r) = release::roll(&still, latest)
        {
            roll(gh, &all, latest, &mut titles, r).await?;
            moved = true;
            all = gh.milestones().await?;
            still = open_named(&all, latest)
                .into_iter()
                .map(|(v, _)| v)
                .filter(|v| *v >= latest.milestone())
                .collect();
        }
        let make = ms::to_make(&still, standing);
        moved |= !make.is_empty();
        for v in make {
            open_or_make(gh, &By::App, &all, &mut titles, v).await?;
        }
        if moved {
            store.update_releases(factory, |r| {
                r.slots_at = Some(now);
                Ok(())
            })?;
        }
        all = gh.milestones().await?;
        if let (Some(current), _) = current_and_next(&all, setup.mode, standing) {
            let held = current.open_issues + current.closed_issues;
            let (mut room, mut out) = (JOINED_MAX.saturating_sub(held), 0);
            for n in joins {
                if room == 0 {
                    out += 1;
                } else if gh.move_from(None, n, current.number).await?.is_ok() {
                    // One a person has placed since the read takes no room.
                    room -= 1;
                }
            }
            if out > 0 {
                eprintln!(
                    "industry-workshop: the milestone {} is full for closed tickets \
                     ({JOINED_MAX}): {out} of them do not join it",
                    current.title
                );
            }
            // Those that wait are read again by the next pass.
            if read_from.is_some() {
                store.update_releases(factory, |r| {
                    r.read_from = read_from;
                    Ok(())
                })?;
            }
        }
        let pass = Pass {
            gh,
            setup,
            store,
            all: &all,
            latest,
            now,
        };
        // One that was cut off first: it needs no sync, since each ticket is read anew.
        let skip = lineup.map(|l| &l.skip);
        let mut placed = pass.go_on(skip).await?;
        if pass.place(due, moved, lineup).await? {
            placed |= pass.go_on(skip).await?;
        }
        if placed {
            all = gh.milestones().await?;
        }
        // After the refill, which fills only an empty next, so a pass after
        // the roll waits for it: a ticket carried over from the minor
        // released joins what the refill took.
        let after = store.releases(factory)?;
        let carry = after.carry;
        let handled = after.refilled.as_deref().and_then(Version::parse);
        if !carry.is_empty()
            && handled.is_some_and(|h| h.milestone() == latest.milestone())
            && let (_, Some((_, next))) = current_and_next(&all, setup.mode, standing)
        {
            for n in &carry {
                // One no longer in the release it was read in is where a
                // person put it, or with its epic.
                let _ = gh.move_from(Some(latest), *n, next.number).await?;
            }
            store.update_releases(factory, |r| {
                r.carry.retain(|n| !carry.contains(n));
                Ok(())
            })?;
            all = gh.milestones().await?;
        }
    }
    let (epics, untold) = gh.epics(OPEN_REUSE, &setup.allowed).await?;
    // As they are now, a press during this pass included.
    let kept = store.releases(factory)?;
    let holds = match current_and_next(&all, setup.mode, standing).0 {
        Some(current) => unreleased(gh, &kept, current.number).await?,
        None => Vec::new(),
    };
    let mut out = view(
        setup,
        &all,
        &tags,
        &epics,
        rows(&holds),
        kept.pending.clone(),
    );
    out.bump = read.filter(|b| kept.pending.as_ref().is_some_and(|p| p.pull == b.number));
    let known = !unknown && untold.unknown.is_empty();
    if known && let Some(p) = roll_forward(gh, setup, store, &out, now).await? {
        out.pending = Some(p);
        out.buttons = Buttons::default();
    }
    // Last, so a pass that failed on the way leaves it to the next one.
    if kept.dropped.is_some() {
        out.dropped = store.update_releases(factory, |r| Ok(r.dropped.take()))?;
    }
    if let (Some(f), Some(next)) = (&kept.filling, &out.next)
        && f.into == next.number
    {
        let one = |l: &filling::Left| LeftOut {
            issue: l.issue,
            why: l.why.said(),
        };
        out.left_out = f.left.iter().map(one).collect();
    }
    let unsaid = if kept.unsaid.is_empty() {
        Vec::new()
    } else {
        store.update_releases(factory, |r| Ok(std::mem::take(&mut r.unsaid)))?
    };
    Ok((out, unsaid))
}

/// The open issues of the milestone `p` releases, among `all`: those that
/// came into it after its bump was prepared, since a bump holds only closed
/// ones. None when that milestone is not open any more.
async fn gained(gh: &Reach, all: &[Milestone], p: &Pending) -> Result<Vec<u64>, Failed> {
    let v = Version::parse(&p.version)
        .ok_or_else(|| Failed::said(format!("store: {:?} is not a version", p.version)))?
        .milestone();
    let Some(m) = all
        .iter()
        .find(|m| m.open && ms::parse_title(&m.title).is_some_and(|(o, _)| o == v))
    else {
        return Ok(Vec::new());
    };
    Ok(gh
        .members(m.number)
        .await?
        .into_iter()
        .filter(|i| i.open)
        .map(|i| i.issue)
        .collect())
}

/// The issues of a milestone as the release rules read them: each with
/// whether it is held, by industry's label or by a person's hold in the
/// store.
fn as_members(
    store: &Store,
    factory: &str,
    read: &[InRelease],
) -> Result<Vec<release::Member>, String> {
    read.iter()
        .map(|i| {
            Ok(release::Member {
                issue: i.issue,
                open: i.open,
                completed: i.completed,
                held: store.hold(factory, i.issue)?.is_some(),
                open_pull: i.open_pull,
            })
        })
        .collect()
}

/// One kind of release as a pass weighs it: the version it makes, the
/// milestone's title and short version, and whether it is done.
struct Weighed {
    kind: Kind,
    version: Version,
    title: String,
    short: String,
    done: Result<Vec<Held>, release::NotYet>,
}

/// The release rolled forward when `[release] roll = "prepare"` and one is
/// done (spec `docs/specs/2026-11-12-release-target.md`, "The release rolls
/// on its own"). Only when the view's counts say it may be done: then,
/// under the press lock a person's press takes too, the tags, milestones
/// and the issues of each release are read from GitHub again and weighed
/// by `queue::release`'s rules. The one picked is prepared as the App
/// through the code a person's Prepare runs, and holds exactly the issues
/// read here. What kept each other one back is kept for Obeya. A pass that
/// finds the lock taken leaves the decision to the next one.
async fn roll_forward(
    gh: &Reach,
    setup: &Setup,
    store: &Store,
    v: &View,
    now: i64,
) -> Result<Option<Pending>, String> {
    let Some(rel) = setup
        .release
        .as_ref()
        .filter(|r| r.roll == settings::Roll::Prepare)
    else {
        return Ok(None);
    };
    if setup.mode != settings::Milestones::Industry || v.own_releases || v.pending.is_some() {
        return Ok(None);
    }
    let patch_may = v
        .current
        .as_ref()
        .is_some_and(|c| release::patch_may_be_done(c.open_issues, v.patch_holds.len()).is_ok());
    let minor_may = v
        .next
        .as_ref()
        .is_some_and(|n| release::minor_may_be_done(n.open_issues, n.closed_issues).is_ok());
    if !patch_may && !minor_may {
        return Ok(None);
    }
    let factory = setup.factory.as_str();
    let Some(_pressing) = store.pressing(factory) else {
        return Ok(None);
    };
    let kept = store.releases(factory)?;
    if kept.pending.is_some() {
        return Ok(None);
    }
    let tags = gh.tags().await?;
    let standing = ms::standing(&tags);
    if matches!(standing, Standing::Pre(_)) {
        return Ok(None);
    }
    let all = gh.milestones().await?;
    let (current, next) = current_and_next(&all, setup.mode, standing);
    let released: BTreeSet<u64> = kept.done.iter().flat_map(|d| d.holds.clone()).collect();
    let weigh = async |kind: Kind, version: Version, m: &Milestone| -> Result<Weighed, String> {
        let read = gh.members(m.number).await?;
        let members = as_members(store, factory, &read)?;
        let done = match kind {
            Kind::Patch => release::patch_done(&members, &released),
            _ => release::minor_done(&members),
        }
        .and_then(|holds| {
            let declined = kept.declined.as_ref().is_some_and(|d| {
                d.kind == kind
                    && d.version == version.to_string()
                    && release::declined(&d.holds, &holds)
            });
            if declined {
                return Err(release::NotYet::Declined);
            }
            Ok(read
                .iter()
                .filter(|i| holds.contains(&i.issue))
                .map(|i| Held {
                    issue: i.issue,
                    title: i.title.clone(),
                    kind: i.kind,
                })
                .collect())
        });
        Ok(Weighed {
            kind,
            version,
            title: m.title.clone(),
            short: ms::parse_title(&m.title)
                .map(|(v, _)| short(v))
                .unwrap_or_default(),
            done,
        })
    };
    let patch = match (patch_may, current, standing.patch()) {
        (true, Some(c), Some(ver)) => Some(weigh(Kind::Patch, ver, c).await?),
        _ => None,
    };
    let minor = match (minor_may, next) {
        (true, Some((ver, m))) => Some(weigh(Kind::Minor, ver, m).await?),
        _ => None,
    };
    let none = Err(release::NotYet::Unfinished);
    let pick = release::ready(
        patch.as_ref().map_or(&none, |w| &w.done),
        minor.as_ref().map_or(&none, |w| &w.done),
        false,
    );
    let chosen = match pick {
        Some(release::Pick::Patch) => patch.as_ref(),
        Some(release::Pick::Minor) => minor.as_ref(),
        None => None,
    };
    let mut checked: Vec<Checked> = [&patch, &minor]
        .into_iter()
        .flatten()
        .filter_map(|w| {
            w.done.as_ref().err().map(|why| Checked {
                kind: w.kind,
                version: w.version.to_string(),
                at: now,
                why: why.said(&w.short),
            })
        })
        .collect();
    let mut prepared = None;
    if let Some(w) = chosen
        && let Ok(holds) = &w.done
    {
        let by = Who {
            who: By::App,
            login: INDUSTRY,
            said: "prepared by industry on its own: every issue in it is closed".to_owned(),
        };
        match open_release(
            gh,
            setup,
            rel,
            store,
            &by,
            w.kind,
            w.version,
            &w.title,
            holds.clone(),
            now,
        )
        .await
        {
            Ok(p) => prepared = Some(p),
            Err(Refused::Conflict(why) | Refused::Outdated(why) | Refused::Closed(why)) => checked.push(Checked {
                kind: w.kind,
                version: w.version.to_string(),
                at: now,
                why,
            }),
            Err(
                Refused::Failed(e) | Refused::SignedOut(e) | Refused::Begun { why: e, .. },
            ) => checked.push(Checked {
                kind: w.kind,
                version: w.version.to_string(),
                at: now,
                why: format!(
                    "The code host did not take the version bump ({e}). The next pass tries again."
                ),
            }),
        }
    }
    store.update_releases(factory, |r| {
        r.checked = checked;
        Ok(())
    })?;
    Ok(prepared)
}

/// Who prepares a release: as whom it is written, the login the record
/// names, and how the bump's text says it was made.
struct Who<'a> {
    who: By,
    login: &'a str,
    said: String,
}

/// Opens the version bump of `version` and records it as pending: the one
/// step a person's Prepare and an automatic roll share. The caller holds
/// the press lock. `holds` is what it releases.
#[allow(clippy::too_many_arguments)]
async fn open_release(
    gh: &Reach,
    setup: &Setup,
    release: &settings::Release,
    store: &Store,
    by: &Who<'_>,
    kind: Kind,
    version: Version,
    title: &str,
    holds: Vec<Held>,
    now: i64,
) -> Result<Pending, Refused> {
    let base = gh.base(&release.files).await.map_err(failed)?;
    let files =
        ms::bump(&base.files, &release.pattern, &version.to_string()).map_err(Refused::Conflict)?;
    let list: String = holds
        .iter()
        .map(|r| format!("- #{} {}\n", r.issue, r.title))
        .collect();
    let bump = Bump {
        branch: bump_branch(version),
        title: format!("release {}", version.tag()),
        body: format!(
            "Release {} of {title}, {}.\n\n\
             {}\nIndustry tags the merge commit {} once a person merges this.\n",
            version.tag(),
            by.said,
            if list.is_empty() {
                String::new()
            } else {
                format!("It releases:\n\n{list}")
            },
            version.tag()
        ),
        files,
    };
    let opened = gh
        .propose(&by.who, &base, &bump)
        .await
        .map_err(|f| stopped(f, false))?;
    let pull = opened.number;
    let pending = Pending {
        version: version.to_string(),
        kind,
        pull,
        pressed_by: by.login.to_owned(),
        pressed_at: now,
        holds: holds.iter().map(|r| r.issue).collect(),
        head: opened.head,
        url: opened.url,
        changes: holds,
        auto: by.who == By::App,
    };
    store
        .update_releases(&setup.factory, |r| match &r.pending {
            // Not reached while presses are one at a time; kept so a
            // recorded press is never overwritten.
            Some(p) => Err(format!(
                "pull request #{pull} is open, but {} already waits on #{}",
                p.version, p.pull
            )),
            None => {
                r.pending = Some(pending.clone());
                r.checked.clear();
                Ok(())
            }
        })
        .map_err(|why| Refused::Begun {
            why,
            signed_out: false,
        })?;
    Ok(pending)
}

/// The roll after a release: the backlog retitled one minor up under its
/// own name, then a fresh next made at the backlog's old version. In that
/// order, so a pass between the two never reads a backlog that is gone, and
/// the pass after it only makes the next.
async fn roll(
    gh: &Reach,
    all: &[Milestone],
    latest: Version,
    titles: &mut Vec<String>,
    r: release::Roll,
) -> Result<(), String> {
    let (_, backlog) = open_named(all, latest)
        .into_iter()
        .find(|(v, _)| match r.backlog {
            Some((from, _)) => *v == from,
            None => *v > r.next,
        })
        .ok_or_else(|| format!("the backlog after {} is not open", r.next))?;
    let (_, name) = ms::parse_title(&backlog.title)
        .ok_or_else(|| format!("{:?} is not industry's title", backlog.title))?;
    // None: a pass before this one retitled it, then stopped.
    if let Some((_, to)) = r.backlog {
        let title = ms::title(to, &name);
        gh.edit(&By::App, backlog.number, Some(&title), None)
            .await?;
        titles.push(title);
    }
    // The backlog's name was given to its old version, which the next
    // takes now: the same history would give the same name again.
    let mut history = ms::history(titles, r.next);
    history.push(name);
    let made = ms::title(r.next, &ms::next_name(&history, r.next));
    gh.make(&By::App, &made).await?;
    titles.push(made);
    Ok(())
}

/// What the placing part of a pass reads from.
struct Pass<'a> {
    gh: &'a Reach,
    setup: &'a Setup,
    store: &'a Store,
    /// Every milestone, as they are after this pass made its own.
    all: &'a [Milestone],
    latest: Version,
    /// When the pass began, seconds since the epoch.
    now: i64,
}

impl Pass<'_> {
    /// The open milestone of version `v`.
    fn milestone(&self, v: Version) -> Option<&Milestone> {
        open_named(self.all, self.latest)
            .into_iter()
            .find(|(o, _)| *o == v.milestone())
            .map(|(_, m)| m)
    }

    /// Strays placed, then the refill chosen when a release is due ([`Pass::go_on`] places
    /// it). True when one was chosen. `moved`: this
    /// pass changed the milestones, so no sync has read them yet.
    async fn place(&self, due: Due, moved: bool, lineup: Option<&Lineup>) -> Result<bool, String> {
        let factory = self.setup.factory.as_str();
        let handled = self.latest.milestone().to_string();
        if due == Due::Start {
            store_handled(self.store, factory, &handled)?;
        }
        let versions: Vec<Version> = open_named(self.all, self.latest)
            .into_iter()
            .map(|(v, _)| v)
            .collect();
        let Some(slots) = release::slots(&versions, self.latest) else {
            return Ok(false);
        };
        let slots_at = self.store.releases(factory)?.slots_at;
        let Some(l) = lineup.filter(|l| !moved && slots_at.is_none_or(|t| l.read_from > t)) else {
            return Ok(false);
        };
        let mut view = l.view.clone();
        let mut skip = l.skip.clone();
        if let Some(control) = self.setup.control {
            skip.insert(control);
        }
        let backlog = slots.backlog.milestone();
        let kept = self.store.update_releases(factory, |r| {
            r.forget_moved(&view, l.read_from, backlog);
            Ok(r.clone())
        })?;
        let filling = kept.filling.iter().flat_map(|f| &f.waiting);
        let filling: BTreeSet<u64> = filling.map(|w| w.issue).collect();
        // The filling places its own, and what a person took out of a release stays,
        // a part of an epic too.
        let mut strays = release::strays_except(&view, &slots, &skip);
        strays.retain(|w| !kept.stays.contains_key(&w.issue) && !filling.contains(&w.issue));
        // One that was refused waits behind the others, the last tried last: they would
        // have every place of each pass.
        let mut refused = kept.refused_strays.clone();
        refused.retain(|n, _| strays.iter().any(|w| w.issue == *n));
        strays.sort_by_key(|w| refused.get(&w.issue).copied());
        // A few at a time, so a project made managed with hundreds of
        // tickets in no release does not spend the App's rate limit in
        // one pass. The rest wait for a sync that read these.
        let strays = queue::first(strays, |_| 1, queue::WRITES_PER_PASS);
        if !strays.is_empty() {
            // Marked before the writes: one refused by the rate limit
            // ends the pass, and the next waits for a fresh read.
            let now = self.now;
            self.store.update_releases(factory, |r| {
                r.slots_at = Some(r.slots_at.map_or(now, |t| t.max(now)));
                Ok(())
            })?;
        }
        let keep_refused = |refused: &BTreeMap<u64, i64>| {
            self.store.update_releases(factory, |r| {
                r.refused_strays.clone_from(refused);
                Ok(())
            })
        };
        if refused != kept.refused_strays {
            keep_refused(&refused)?;
        }
        for w in strays {
            let Some(m) = self.milestone(w.to) else {
                continue;
            };
            // What a person placed since the queue was read stays there, and
            // the refill below reads it so.
            let was = view.releases.get(&w.issue).copied();
            let from_backlog = was.is_some_and(|v| v.milestone() == backlog);
            let now = match self.stray(was, from_backlog, w.issue, m.number).await {
                Ok(Ok(())) => Some(w.to),
                Ok(Err(now)) => {
                    skip.insert(w.issue);
                    now
                }
                Err(e) if e.heap() == reach::Heap::Site => return Err(e.said),
                // One ticket's own: the others go on, and a later pass tries it again.
                Err(e) => {
                    self.log(&e.said);
                    refused.insert(w.issue, self.now);
                    keep_refused(&refused)?;
                    skip.insert(w.issue);
                    was
                }
            };
            match now {
                Some(v) => view.releases.insert(w.issue, v),
                None => view.releases.remove(&w.issue),
            };
        }
        if due != Due::Released {
            return Ok(false);
        }
        let next = self
            .milestone(slots.next)
            .ok_or_else(|| format!("the next release {} is not open", slots.next))?;
        let kept = self.store.releases(factory)?;
        let facts = Facts {
            finished: BTreeMap::new(),
            urgent: l.urgent.clone(),
        };
        let board = release::board(&l.order, &view, &slots, &facts);
        let in_next: Vec<u64> = board
            .next
            .iter()
            .flat_map(|u| u.tickets.iter().map(|t| t.issue))
            .collect();
        let chosen = release::chosen_in(&in_next, &kept.chosen, next.number);
        let shipped = kept
            .done
            .iter()
            .rev()
            .find(|d| {
                d.kind != Kind::Patch
                    && Version::parse(&d.version)
                        .is_some_and(|v| v.milestone() == self.latest.milestone())
            })
            .map(|d| d.holds.len())
            .or_else(|| {
                self.milestone(self.latest)
                    .and_then(|m| usize::try_from(m.closed_issues).ok())
            })
            .unwrap_or(0);
        // The tracker's own count as well as the sync's: an issue the sync
        // did not read keeps the next release from being taken as empty.
        if next.open_issues == 0 && release::wants_refill(&board, chosen) {
            let size = release::refill_size(shipped);
            return self
                .choose(&board, &slots, next, size, &skip, &handled)
                .await;
        }
        store_handled(self.store, factory, &handled)?;
        Ok(false)
    }

    /// One stray's move into milestone `m`. One that stands in the backlog, a part whose
    /// epic is elsewhere, stays there when a person took it back. As [`Reach::move_from`].
    async fn stray(
        &self,
        was: Option<Version>,
        from_backlog: bool,
        issue: u64,
        m: u64,
    ) -> Result<Result<(), Option<Version>>, Failed> {
        let Some(backlog) = was.filter(|_| from_backlog) else {
            return self.gh.move_from(was, issue, m).await;
        };
        let planned = self
            .store
            .releases(&self.setup.factory)
            .ok()
            .and_then(|r| r.planned.get(&issue).cloned());
        match (self.gh)
            .out_of_backlog(backlog, issue, m, planned, None)
            .await?
        {
            reach::Turn::In { .. } => Ok(Ok(())),
            reach::Turn::Stays(why) => {
                let there = why.stays();
                if there {
                    let kept = self.store.update_releases(&self.setup.factory, |r| {
                        r.stays.insert(issue, why);
                        Ok(())
                    });
                    if let Err(e) = kept {
                        self.log(&e);
                    }
                }
                Ok(Err(was.filter(|_| there)))
            }
        }
    }
}

/// Keeps `handled` as the release whose roll and refill are done.
fn store_handled(store: &Store, factory: &str, handled: &str) -> Result<(), String> {
    store.update_releases(factory, |r| {
        r.refilled = Some(handled.to_owned());
        Ok(())
    })
}

/// Opens the closed milestone of version `v` again, or makes it with a fresh
/// name when there is none, and gives its title. A closed one is not made
/// twice: GitHub refuses a second milestone of the same title. `titles` is
/// every title so far, and gets the new one, so two made in one pass never
/// share a word.
async fn open_or_make(
    gh: &Reach,
    who: &By,
    all: &[Milestone],
    titles: &mut Vec<String>,
    v: Version,
) -> Result<String, Failed> {
    let again = all
        .iter()
        .find(|m| !m.open && ms::parse_title(&m.title).is_some_and(|(o, _)| o == v));
    if let Some(m) = again {
        gh.edit(who, m.number, None, Some(true)).await?;
        return Ok(m.title.clone());
    }
    let name = ms::next_name(&ms::history(titles, v), v);
    let made = ms::title(v, &name);
    gh.make(who, &made).await?;
    titles.push(made.clone());
    Ok(made)
}

/// The closed issues of the current milestone no release took yet.
async fn unreleased(gh: &Reach, kept: &Releases, current: u64) -> Result<Vec<Held>, Failed> {
    let released: Vec<u64> = kept.done.iter().flat_map(|d| d.holds.clone()).collect();
    Ok(gh
        .closed_held(current)
        .await?
        .into_iter()
        .filter(|h| !released.contains(&h.issue))
        .collect())
}

fn rows(held: &[Held]) -> Vec<Row> {
    held.iter()
        .map(|h| Row {
            number: h.issue,
            title: h.title.clone(),
        })
        .collect()
}

/// What `login` pressed, as them: the person whose user token the
/// workshop lends under `person`. Writes it to GitHub through the
/// person's site and says what was done.
pub async fn press(
    sites: &Sites,
    setup: &Setup,
    store: &Store,
    login: &str,
    person: PersonKey,
    what: &Press,
    now: i64,
) -> Result<Pressed, Refused> {
    let gh = &Reach::press(sites);
    if what.releases() {
        writer(gh, &person).await?;
    }
    if matches!(what, Press::Pull { .. }) {
        may_pull(sites, &person).await?;
    }
    let as_person = By::Person(person);
    if setup.mode != settings::Milestones::Industry {
        return Err(conflict("a person keeps this factory's milestones by hand"));
    }
    if what.releases() && setup.release.is_none() {
        return Err(conflict(
            "this factory has no [release] settings, so it makes no releases",
        ));
    }
    let tags = gh.tags().await.map_err(failed)?;
    let standing = ms::standing(&tags);
    if what.releases() && matches!(standing, Standing::Pre(_)) {
        return Err(conflict(
            "the project makes its own releases: its milestones follow its tags",
        ));
    }
    let latest = standing.base();
    let all = gh.milestones().await.map_err(failed)?;
    let (current, next) = current_and_next(&all, setup.mode, standing);
    match what {
        Press::Pull { epic, into } => {
            let target = match into {
                Target::Current => current,
                Target::Next => next.map(|(_, m)| m),
                // Only an open milestone of industry's, at or after the
                // current one: an old one, a person's major or a project's
                // own takes no pulls.
                Target::Milestone(n) => open_named(&all, latest)
                    .into_iter()
                    .find(|(v, m)| m.number == *n && *v >= latest.milestone())
                    .map(|(_, m)| m),
            }
            .ok_or_else(|| conflict("that milestone is not made yet; try again in a minute"))?;
            let (epics, texts) = gh.epics(0, &setup.allowed).await.map_err(failed)?;
            if texts.unknown.contains(epic) || texts.unlabelled.contains(epic) {
                return Err(conflict(format!(
                    "whose text makes #{epic} an epic could not be read; try again in a minute"
                )));
            }
            let e = epics
                .iter()
                .find(|e| e.number == *epic)
                .ok_or_else(|| conflict(format!("#{epic} is not an open epic")))?;
            let all = std::iter::once(e.number).chain(e.parts.iter().copied());
            for (at, n) in all.enumerate() {
                gh.set(&as_person, n, target.number)
                    .await
                    .map_err(|f| stopped(f, at > 0))?;
            }
            Ok(Pressed::said(format!(
                "#{epic} and its parts are in {}",
                target.title
            )))
        }
        Press::Drop { milestone } => {
            let open = open_named(&all, latest);
            let versions: Vec<Version> = open.iter().map(|(v, _)| *v).collect();
            let extra = release::extra(&versions, latest);
            let m = open
                .into_iter()
                .find(|(v, m)| m.number == *milestone && extra.contains(v))
                .map(|(_, m)| m)
                .ok_or_else(|| {
                    conflict("only a milestone between next and the backlog can be dropped")
                })?;
            if m.open_issues + m.closed_issues > 0 {
                return Err(conflict(format!(
                    "{} holds issues: move its epics out first",
                    m.title
                )));
            }
            gh.edit(&as_person, m.number, None, Some(false))
                .await
                .map_err(|f| stopped(f, false))?;
            Ok(Pressed::said(format!("{} is dropped", m.title)))
        }
        Press::Patch { version: shown } | Press::Release { version: shown } => {
            let Some(release) = &setup.release else {
                unreachable!("refused above")
            };
            let _pressing = store.pressing(&setup.factory).ok_or_else(|| {
                conflict("another release press is being handled: try again in a minute")
            })?;
            let kept = store.releases(&setup.factory).map_err(failed)?;
            if let Some(p) = &kept.pending {
                return Err(conflict(format!(
                    "{} waits on pull request #{}: merge or close it first",
                    p.version, p.pull
                )));
            }
            let still = |v: Version| {
                same_version(shown.as_deref(), &v.to_string()).map_err(|showed| {
                    Refused::Outdated(format!(
                        "{showed}, but the next release is {v}. Load the page again."
                    ))
                })
            };
            let (version, kind, holds, title) = if matches!(what, Press::Patch { .. }) {
                let patch = standing.patch().ok_or_else(|| {
                    conflict("there is no release yet: the first one is the next milestone's")
                })?;
                still(patch)?;
                let current =
                    current.ok_or_else(|| conflict("the current milestone is not made yet"))?;
                let holds = unreleased(gh, &kept, current.number)
                    .await
                    .map_err(failed)?;
                (patch, Kind::Patch, holds, current.title.clone())
            } else {
                let (v, m) = next.ok_or_else(|| conflict("there is no next milestone yet"))?;
                still(v)?;
                if m.open_issues > 0 {
                    return Err(conflict(format!(
                        "{} still has {} open issues",
                        m.title, m.open_issues
                    )));
                }
                let kind = Kind::Minor;
                let holds = gh.closed_held(m.number).await.map_err(failed)?;
                (v, kind, holds, m.title.clone())
            };
            let by = Who {
                who: as_person,
                login,
                said: format!("pressed by @{login} in the Milestones view"),
            };
            let pending = open_release(
                gh, setup, release, store, &by, kind, version, &title, holds, now,
            )
            .await?;
            let pull = pending.pull;
            Ok(Pressed {
                said: format!("Pull request #{pull} bumps the version to {version}"),
                pending: Some(pending),
            })
        }
    }
}

/// Puts ticket `issue` in milestone `milestone` as the person whose user
/// token the workshop lends under `person`, through the person's
/// site: Obeya's moves and a filed ticket's release. What failed is said
/// as a clause in our words, for the caller's sentence.
pub async fn place(
    sites: &Sites,
    person: PersonKey,
    issue: u64,
    milestone: u64,
) -> Result<(), Refused> {
    Reach::press(sites)
        .set(&By::Person(person), issue, milestone)
        .await
        .map_err(|f| {
            failed(Failed {
                said: f.clause(),
                ..f
            })
        })
}

/// [`place`] of a move that an applied plan of Auto release makes to the backlog. Gives
/// the code host's event of it, where it can be told.
pub async fn place_planned(
    sites: &Sites,
    person: PersonKey,
    issue: u64,
    milestone: u64,
) -> Result<Option<filling::Event>, Refused> {
    Reach::press(sites)
        .set_planned(&By::Person(person), issue, milestone)
        .await
        .map_err(|f| {
            failed(Failed {
                said: f.clause(),
                ..f
            })
        })
}

/// What a press did: what the page says, and the release it prepared, if it
/// prepared one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pressed {
    pub said: String,
    pub pending: Option<Pending>,
}

impl Pressed {
    fn said(said: String) -> Pressed {
        Pressed {
            said,
            pending: None,
        }
    }
}

/// A press that may or may not be made now, and why not, in the person's
/// words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Can {
    pub can: bool,
    pub why: Option<String>,
}

impl Can {
    fn yes() -> Can {
        Can {
            can: true,
            why: None,
        }
    }

    fn no(why: impl Into<String>) -> Can {
        Can {
            can: false,
            why: Some(why.into()),
        }
    }
}

/// Whether a release of a kind is prepared: its bump pull request is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    None,
    Prepared,
}

/// A version bump as Obeya names it, its pull request's number and where a
/// person opens it: on Obeya's wire as an offer's `pull`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BumpRef {
    pub number: u64,
    pub url: Option<String>,
}

/// One kind of release as Obeya offers it: the version it makes, whether
/// it is prepared, whether each of its two presses can be made now, its
/// bump and, while prepared, what it holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub version: Option<String>,
    pub state: Stage,
    pub prepare: Can,
    pub release: Can,
    pub pull: Option<BumpRef>,
    pub changes: Vec<Held>,
    /// The release notes the bump writes. Industry's bump writes none.
    pub notes: Option<String>,
    /// Whether it rolls forward on its own, and where that stands.
    pub roll: Rolling,
}

/// Where a release stands on rolling forward on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RollState {
    /// It does not roll on its own: `[release] roll` is off, or the
    /// factory makes no releases this way.
    Off,
    /// Something keeps it back, which `why` says.
    Waiting,
    /// It is done, so the next pass prepares it.
    Due,
    /// Its bump is open, and waits on its checks or a person's Release
    /// press.
    Prepared,
}

/// A release's roll as Obeya shows it: the setting, the state, when the
/// state was reached as far as industry knows (RFC 3339, else null), and
/// why, null when there is nothing to say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Rolling {
    pub mode: settings::Roll,
    pub state: RollState,
    pub at: Option<String>,
    pub why: Option<String>,
    /// The open bump was prepared by the roll, not by a person's press.
    /// False when no bump is open.
    pub auto: bool,
}

pub const ROLL_OFF: &str = "A person prepares each release: rolling forward is off.";

fn stamp(t: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

/// The minor and the patch release, as Obeya offers them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Offers {
    pub minor: Offer,
    pub patch: Offer,
}

pub const NO_SETTING: &str = "This factory has no release setting.";
pub const BY_HAND: &str = "The milestones are kept by hand.";
pub const OWN_RELEASES: &str = "The project makes its own releases.";
pub const WAITS: &str = "A version bump waits to be released.";
pub const PREPARE_FIRST: &str = "Prepare the release first.";
pub const OTHER_WAITS: &str = "Another version bump waits to be released.";
const RECORDING: &str = "The last release is still being recorded.";
const NO_NEXT: &str = "There is no next release yet.";
const NO_RELEASE_YET: &str = "There is no release yet. The first one is the next release.";
const NO_CURRENT: &str = "The current release is not made yet.";
pub const BUMP_CLOSED: &str = "The version bump is closed.";
pub const BUMP_CHANGED: &str = "The version bump has changed since it was prepared.";
const BUMP_CONFLICTS: &str = "The version bump has conflicts to resolve.";
pub const BUMP_CHECKS: &str = "The checks of the version bump have not passed yet.";
const BUMP_BLOCKED: &str = "The version bump waits on a check or a review it needs.";
const BUMP_BEHIND: &str = "The version bump is behind the main branch.";
const BUMP_DRAFT: &str = "The version bump is a draft.";
pub const BUMP_UNKNOWN: &str = "Whether the version bump can be merged is not known yet.";

fn open_said(n: u64, release: &str) -> String {
    if n == 1 {
        format!("1 ticket in {release} is still open.")
    } else {
        format!("{n} tickets in {release} are still open.")
    }
}

/// Whether a prepared bump, as last read, may be merged now: open, at the
/// head it was prepared with, mergeable as the code host says, and its
/// checks passed or none. Pure, so each refusal is tested. It fails
/// closed: a merge state or a reason not known, and checks that did not
/// read, refuse, with the reason; 1.x's `unstable` bump (checks not passed,
/// which the adapter's `Mergeable` holds mergeable) is refused by its
/// checks.
pub fn merge_gate(b: &BumpRead, prepared: Option<&str>) -> Result<(), &'static str> {
    if !b.open {
        return Err(BUMP_CLOSED);
    }
    match (prepared, b.head.as_deref()) {
        (Some(p), Some(h)) if p != h => return Err(BUMP_CHANGED),
        (_, None) => return Err(BUMP_UNKNOWN),
        _ => {}
    }
    match b.merge {
        Mergeable::Yes => match b.checks {
            Some(Overall::Pass | Overall::None) => Ok(()),
            Some(Overall::Fail | Overall::Pending | Overall::Unknown) => Err(BUMP_CHECKS),
            None => Err(BUMP_UNKNOWN),
        },
        Mergeable::No(NotMergeable::Conflict) => Err(BUMP_CONFLICTS),
        Mergeable::No(NotMergeable::ChecksFailing) => Err(BUMP_CHECKS),
        Mergeable::No(NotMergeable::Behind) => Err(BUMP_BEHIND),
        Mergeable::No(NotMergeable::Draft) => Err(BUMP_DRAFT),
        Mergeable::No(NotMergeable::Blocked | NotMergeable::ReviewWanted) => Err(BUMP_BLOCKED),
        Mergeable::No(_) | Mergeable::Unknown => Err(BUMP_UNKNOWN),
    }
}

/// The minor and the patch release as Obeya offers them, from the view the
/// pass read and the release pending in the store now, which a press since
/// the pass may have set. Built on the page's own buttons: a release can be
/// prepared exactly when the page's button for it is there and enabled.
/// `roll`: the factory's `[release] roll`, None without release settings.
/// `kept`: the releases in the store now, for the pending bump and what the
/// last pass found against rolling each one forward.
pub fn offers(v: &View, roll: Option<settings::Roll>, kept: &Releases) -> Offers {
    let release = roll.is_some();
    let pending = kept.pending.as_ref();
    let block = if !release {
        Some(NO_SETTING)
    } else if v.hand {
        Some(BY_HAND)
    } else if v.own_releases {
        Some(OWN_RELEASES)
    } else {
        None
    };
    let standing = ms::standing(&v.latest.iter().cloned().collect::<Vec<_>>());
    let next_version = || {
        v.next
            .as_ref()
            .and_then(|n| ms::parse_title(&n.title))
            .map(|(ver, _)| ver.to_string())
    };
    let patch_version = || {
        v.current
            .as_ref()
            .and(standing.patch())
            .map(|ver| ver.to_string())
    };
    let offer = |kind: Kind| {
        let prepared = pending.filter(|p| p.kind == kind);
        let button = match kind {
            Kind::Patch => v.buttons.patch.clone(),
            _ => v.buttons.minor.clone(),
        };
        let version = match prepared {
            Some(p) => Some(p.version.clone()),
            None => button.clone().or_else(|| match kind {
                Kind::Patch => patch_version(),
                _ => next_version(),
            }),
        };
        let prepare = if let Some(b) = block {
            Can::no(b)
        } else if pending.is_some() {
            Can::no(WAITS)
        } else if button.is_none() {
            Can::no(if v.pending.is_some() {
                RECORDING
            } else {
                match kind {
                    Kind::Patch if v.latest.is_none() => NO_RELEASE_YET,
                    Kind::Patch => NO_CURRENT,
                    _ => NO_NEXT,
                }
            })
        } else {
            match (kind, &v.next) {
                (Kind::Minor, Some(n)) if n.open_issues > 0 => {
                    let name = if n.version.is_empty() {
                        &n.title
                    } else {
                        &n.version
                    };
                    Can::no(open_said(n.open_issues, name))
                }
                _ => Can::yes(),
            }
        };
        let release = match prepared {
            None if pending.is_some() => Can::no(OTHER_WAITS),
            None => Can::no(PREPARE_FIRST),
            Some(p) => match v.bump.as_ref().filter(|b| b.number == p.pull) {
                None => Can::no(BUMP_UNKNOWN),
                Some(b) => match merge_gate(b, p.head.as_deref()) {
                    Ok(()) => Can::yes(),
                    Err(why) => Can::no(why),
                },
            },
        };
        let short = match kind {
            Kind::Patch => v.current.as_ref(),
            _ => v.next.as_ref(),
        }
        .map(|m| {
            if m.version.is_empty() {
                m.title.clone()
            } else {
                m.version.clone()
            }
        })
        .unwrap_or_default();
        let patch_first = kind != Kind::Patch
            && v.current.as_ref().is_some_and(|c| {
                release::patch_may_be_done(c.open_issues, v.patch_holds.len()).is_ok()
            });
        let hint = match kind {
            Kind::Patch => v
                .current
                .as_ref()
                .map(|c| release::patch_may_be_done(c.open_issues, v.patch_holds.len())),
            _ => v
                .next
                .as_ref()
                .map(|n| release::minor_may_be_done(n.open_issues, n.closed_issues)),
        };
        let mode = roll.unwrap_or_default();
        let waiting = |why: String, at: Option<i64>| Rolling {
            mode,
            state: RollState::Waiting,
            at: at.and_then(stamp),
            why: Some(why),
            auto: false,
        };
        let checked = kept
            .checked
            .iter()
            .find(|c| c.kind == kind && Some(&c.version) == version.as_ref());
        let rolling = if mode == settings::Roll::Off || block.is_some() {
            Rolling {
                mode,
                state: RollState::Off,
                at: None,
                why: Some(block.unwrap_or(ROLL_OFF).to_owned()),
                auto: false,
            }
        } else if let Some(p) = prepared {
            Rolling {
                mode,
                state: RollState::Prepared,
                at: stamp(p.pressed_at),
                why: None,
                auto: p.auto,
            }
        } else if pending.is_some() {
            waiting(OTHER_WAITS.to_owned(), None)
        } else if let (false, Some(why)) = (prepare.can, prepare.why.clone()) {
            waiting(why, None)
        } else if let Some(Err(not)) = &hint {
            waiting(not.said(&short), None)
        } else if hint.is_none() {
            waiting(release::NotYet::Unfinished.said(&short), None)
        } else if patch_first {
            waiting(release::NotYet::PatchFirst.said(&short), None)
        } else if let Some(c) = checked {
            waiting(c.why.clone(), Some(c.at))
        } else {
            Rolling {
                mode,
                state: RollState::Due,
                at: None,
                why: None,
                auto: false,
            }
        };
        Offer {
            version,
            roll: rolling,
            state: if prepared.is_some() {
                Stage::Prepared
            } else {
                Stage::None
            },
            prepare,
            release,
            pull: prepared.map(|p| BumpRef {
                number: p.pull,
                url: p.url.clone(),
            }),
            changes: prepared.map(|p| p.changes.clone()).unwrap_or_default(),
            notes: None,
        }
    };
    Offers {
        minor: offer(Kind::Minor),
        patch: offer(Kind::Patch),
    }
}

/// What a release press says to a person who may not write to the
/// repository.
pub const MAY_NOT_WRITE: &str = "Your account cannot merge in this repository.";

/// Asks whether the person of `key` may write to the repository, and refuses
/// the press where they may not. A release press asks it before it reads
/// anything else or keeps other presses waiting. False where the answer does
/// not read: the press then writes as the person alone, and nothing as the
/// factory.
async fn writer(gh: &Reach, key: &PersonKey) -> Result<bool, Refused> {
    match gh.may_write(key).await.map_err(failed)? {
        Some(false) => Err(conflict(MAY_NOT_WRITE)),
        may => Ok(may.is_some()),
    }
}

/// What a pull says to a person who may not write to the repository.
pub const MAY_NOT_PULL: &str = "Your account cannot write to this repository.";

/// Asks the same before a pull and before a move in Obeya that sets a
/// milestone, once for all it writes. An answer that does not read refuses it
/// too: only a person known to write moves work between releases.
pub async fn may_pull(sites: &Sites, key: &PersonKey) -> Result<(), Refused> {
    let unread = |what: &str| format!("Nothing was moved. It could not be read {what}");
    match Reach::press(sites).may_write(key).await {
        Ok(Some(true)) => Ok(()),
        Ok(Some(false)) => Err(conflict(MAY_NOT_PULL)),
        Ok(None) => Err(Refused::Failed(unread(reach::MAY_WRITE))),
        Err(f) if f.signed_out => Err(Refused::SignedOut(unread(&f.said))),
        Err(f) => Err(Refused::Failed(unread(&f.said))),
    }
}

/// The sentence a Release press refused for a ticket that came into the
/// release after its bump was prepared, the bump closed or not.
pub fn gained_said(version: &str, n: usize, closed: bool) -> String {
    let then = match closed {
        true => "The bump is closed.",
        false => "Ask someone who may write to the repository to release it.",
    };
    format!("{}. {then}", gained_start(version, n))
}

/// That `n` tickets came into the release of `version` since its bump was
/// prepared.
fn gained_start(version: &str, n: usize) -> String {
    let short =
        Version::parse(version).map_or_else(|| version.to_owned(), |v| short(v.milestone()));
    let what = if n == 1 {
        "a ticket".to_owned()
    } else {
        format!("{n} tickets")
    };
    format!("{short} gained {what} since the bump was prepared")
}

/// What a release press merged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Released {
    pub version: String,
    pub pull: u64,
    pub url: Option<String>,
}

/// The second step of a release: the person whose user token the workshop
/// lends under `person` merges the prepared bump of `kind` as
/// them, read again from GitHub first, its checks among it, so a bump whose
/// checks have not passed, or whose head moved since it was prepared, is
/// refused. So is a pull request that is not the bump industry opened
/// ([`our_bump`]), before anything is written: the next pass drops that
/// release and tells the chat. After a merge the pass tags the
/// merge commit as it does for one made on GitHub, and records who pressed
/// and who merged. A page that `shown` another version than the bump's
/// releases nothing.
pub async fn release_bump(
    sites: &Sites,
    setup: &Setup,
    store: &Store,
    person: PersonKey,
    kind: Kind,
    shown: Option<&str>,
) -> Result<Released, Refused> {
    let gh = &Reach::press(sites);
    let may_write = writer(gh, &person).await?;
    let _pressing = store.pressing(&setup.factory).ok_or_else(|| {
        conflict("Another release press is being handled. Try again in a minute.")
    })?;
    let kept = store.releases(&setup.factory).map_err(failed)?;
    let p = match &kept.pending {
        Some(p) if p.kind == kind => p.clone(),
        Some(_) => return Err(conflict(OTHER_WAITS)),
        None => return Err(conflict(PREPARE_FIRST)),
    };
    same_version(shown, &p.version).map_err(|showed| {
        Refused::Outdated(format!(
            "{showed}, but {} waits to be released. Load the page again.",
            p.version
        ))
    })?;
    let pull = gh.change(p.pull).await.map_err(failed)?;
    our_bump(&p, &pull).map_err(conflict)?;
    if pull.merged {
        return Err(conflict("The version bump is merged already."));
    }
    if !pull.open {
        return Err(conflict(BUMP_CLOSED));
    }
    // An automatic bump was prepared with no issue of its milestone open:
    // one open now came in since, and is not in the bump. A person's bump
    // is released as it always was, so a factory with roll off is not
    // changed.
    if p.auto {
        let all = gh.milestones().await.map_err(failed)?;
        let more = gained(gh, &all, &p).await.map_err(failed)?;
        if !more.is_empty() {
            if !may_write {
                return Err(conflict(gained_said(&p.version, more.len(), false)));
            }
            // The close is the App's: one that failed is no release either.
            gh.close(p.pull).await.map_err(|f| {
                let said = format!(
                    "{}, so it is not released. The close of pull request #{}: {}",
                    gained_start(&p.version, more.len()),
                    p.pull,
                    f.clause()
                );
                stopped(Failed { said, ..f }, false)
            })?;
            store
                .update_releases(&setup.factory, |r| {
                    if r.pending.as_ref() == Some(&p) {
                        r.pending = None;
                    }
                    Ok(())
                })
                .map_err(|why| Refused::Begun {
                    why,
                    signed_out: false,
                })?;
            return Err(Refused::Closed(gained_said(&p.version, more.len(), true)));
        }
    }
    // Checks that do not read refuse the merge: the gate fails closed.
    let checks = gh.checks(&pull.head).await.ok();
    let read = BumpRead::of(p.pull, &pull, checks);
    merge_gate(&read, p.head.as_deref()).map_err(conflict)?;
    match gh
        .merge(&By::Person(person), p.pull, &pull.head)
        .await
        .map_err(|f| stopped(f, false))?
    {
        Merge::Done => Ok(Released {
            version: p.version,
            pull: p.pull,
            url: p.url.or(pull.url),
        }),
        Merge::Refused(why) => Err(Refused::Conflict(why)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A later milestone with only its title of consequence.
    fn shown(number: u64, title: &str) -> Shown {
        Shown {
            number,
            title: title.to_owned(),
            version: "1.0".to_owned(),
            open_issues: 0,
            closed_issues: 0,
            epics: Vec::new(),
        }
    }

    #[test]
    fn extra_text_keeps_the_later_titles_one_a_line() {
        let view = View {
            later: vec![shown(7, "1.1"), shown(8, "1.2")],
            ..Default::default()
        };
        assert_eq!(
            extra_text(settings::Milestones::Industry, &view),
            "1.1\n1.2\n"
        );
    }

    #[test]
    fn extra_text_is_empty_unless_industry_keeps_the_milestones() {
        let view = View {
            later: vec![shown(7, "1.1")],
            ..Default::default()
        };
        for mode in [settings::Milestones::None, settings::Milestones::Hand] {
            assert_eq!(extra_text(mode, &view), "");
        }
    }

    #[test]
    fn extra_new_writes_only_when_the_file_does_not_hold_the_text() {
        assert_eq!(extra_new(Some("1.1\n"), "1.1\n"), None);
        assert_eq!(extra_new(Some(""), ""), None);
        assert_eq!(extra_new(Some("1.0\n"), "1.1\n"), Some("1.1\n".to_owned()));
        // A file that did not read is no reason to keep: it is rewritten.
        assert_eq!(extra_new(None, "1.1\n"), Some("1.1\n".to_owned()));
    }
}
