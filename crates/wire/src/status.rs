//! `industry status --json`: the public [`View`] it prints, and the
//! [`Snapshot`] the loop writes each turn, which stays internal. The view is
//! version [`API`], with a schema and a sample in `api/` that a test holds
//! it to. Its parts are the snapshot's own types today: a change to the
//! snapshot that would change what the view prints fails that test, and is
//! then either added to the view and its schema or kept out of it here.

use serde::{Deserialize, Deserializer, Serialize};

use crate::Seconds;
use crate::events::Envelope;
use crate::hold::Hold;
use crate::line;
use crate::liveness;

/// What the loop writes each turn. A field marked `#[serde(default)]` here
/// or in a [`Pool`]'s factory is one added after the first snapshot. Two
/// reasons keep the defaults. `Pool` and its factories are part of `View`,
/// the `industry status --json` other programs parse, and its API version
/// only adds fields. And `events` is new in 2.0: right after an upgrade,
/// status reads the snapshot the 1.0.x loop left, which has none, until the
/// new loop's first turn writes its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The turn's clock.
    pub at: Seconds,
    pub pools: Vec<Pool>,
    /// The workshop's parts as the liveness check found them this turn; empty
    /// without `[workshop]`. Default: see [`Snapshot`].
    #[serde(default)]
    pub liveness: Vec<liveness::Part>,
    /// The check's latest changes, oldest first, which the workshop puts in the
    /// chat.
    #[serde(default)]
    pub alerts: Vec<liveness::Alert>,
    /// The optional parts the settings switch on, as
    /// `settings::Settings::features` names them. Default: see [`Snapshot`];
    /// empty then says nothing, not that everything is off.
    #[serde(default)]
    pub features: Vec<String>,
    /// Each factory of `[workshop]` with the line's record its last pass
    /// left. Default: see [`Snapshot`].
    #[serde(default)]
    pub lines: Vec<line::Line>,
    /// Whether the disk guard holds every factory, as the loop read its
    /// finding this turn. None from a loop without `--state`. Default: see
    /// [`Snapshot`].
    #[serde(default)]
    pub disk: Option<Disk>,
    /// The newest events the loop raised, oldest first, each with its
    /// factory as `source`: what the workshop's `/annex/obeya` stream relays.
    /// Default: see [`Snapshot`].
    #[serde(default, with = "events_read")]
    pub events: Vec<Envelope>,
}

/// The version of [`View`] that `industry status --json` prints in `api`. A
/// field is only added within it; a change of meaning is a new version.
pub const API: u32 = 2;

/// What `industry status --json` prints and the gate passes to the
/// workshop: the snapshot of the loop's last turn, with the skills the host
/// has in place, under `api` [`API`] (`api/status.schema.json`). A reader
/// refuses another version rather than guess at it. Every field is written;
/// the lists read as empty when left out, so a reader keeps to what it
/// needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    #[serde(deserialize_with = "api")]
    pub api: u32,
    /// The turn's clock.
    pub at: Seconds,
    pub pools: Vec<Pool>,
    /// The workshop's parts as the liveness check found them; empty without
    /// `[workshop]`.
    #[serde(default)]
    pub liveness: Vec<liveness::Part>,
    /// The check's latest changes, oldest first.
    #[serde(default)]
    pub alerts: Vec<liveness::Alert>,
    /// The optional parts the settings switch on. Empty from a loop that
    /// did not name them, which says nothing, not that everything is off.
    #[serde(default)]
    pub features: Vec<String>,
    /// Each factory of `[workshop]` with the line's record its last pass
    /// left.
    #[serde(default)]
    pub lines: Vec<line::Line>,
    /// Whether the disk guard holds every factory; null from a loop without
    /// `--state`.
    #[serde(default)]
    pub disk: Option<Disk>,
    /// The skills from other repositories the host has in place, as
    /// `industry upgrade` recorded them. The loop does not keep them: the
    /// command reads the host's record when it prints the view.
    #[serde(default)]
    pub skill_repos: Vec<SkillRepo>,
    /// The parts' view lists as the workshop's list poll keeps them, read
    /// from the poll's file ([`crate::view_list::FILE`]) under the state
    /// directory when the command prints the view. The loop does not keep
    /// them and neither does the workshop's memory reach here: the poll
    /// writes the file. An absent file is the empty list; a file that is
    /// there and does not read says so with one `unreadable` entry. A
    /// part whose list was refused shows no views and its fault. How long
    /// an entry stays good is the reader's check against its `at`, as the
    /// shell (#2098) will keep it.
    #[serde(default)]
    pub view_lists: Vec<crate::view_list::Entry>,
    /// Each registered annex (#2272, epic #2155 item 9): the factories it
    /// is on for, its release, whether it answered and when its view list
    /// last read, as the command puts the settings beside the view lists
    /// when it prints the view. The loop does not keep them. Empty when
    /// the settings register no annex or none were read.
    #[serde(default)]
    pub annexes: Vec<Annex>,
    /// The newest events the loop raised, oldest first, at most
    /// [`EVENTS_KEPT`], each with its factory as `source`. The workshop sends
    /// the ones it has not seen on the `/annex/obeya` stream of their factory.
    #[serde(default, with = "events_read")]
    pub events: Vec<Envelope>,
    /// The served APIs and the version of each, as [`crate::SERVED_APIS`]
    /// names them (`{"obeya": "2.0", ...}`). Empty from a writer before
    /// 2.1, which said nothing of them.
    #[serde(default)]
    pub apis: std::collections::BTreeMap<String, String>,
}

/// One embedded plugin of a registered annex, as `industry status` lists
/// it beside its release (#2527): the folder's name under `plugin/`, the
/// package digest the annex's kept vouched set carries for it, and
/// whether it has been delivered to the factories the annex is on for.
/// The shape is closed, every field written; the read of the kept set is
/// the command's, as the view lists are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnexPlugin {
    /// The plugin's folder name, as the kept set names it.
    pub name: String,
    /// The package digest the kept set carries: the sha256 of the
    /// plugin's package index, never one recomputed from a claim.
    pub digest: String,
    /// Whether the plugin has been delivered to the factories the annex
    /// is on for. False for every plugin until a release delivers
    /// (#2527 A4): nothing delivers yet.
    pub delivered: bool,
}

/// One registered annex as `industry status` lists it (#2272): its
/// name, the factories it is on for, the release industry runs of it,
/// its embedded plugins beside that release (#2527), whether it answered
/// the workshop's last ask for its view list, and when that list last
/// read. Every field is written, null where it is not known; the shape
/// is closed as a view list entry's is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Annex {
    /// The annex's name, as its `[annex.<name>]` entry registers it.
    pub name: String,
    /// The factories it is on for, by name: each factory's own `[workshop]
    /// annexes`, else industry's.
    pub factories: Vec<String>,
    /// The tag of the release industry runs of it; None when industry
    /// runs none (the plant runs elsewhere).
    #[serde(deserialize_with = "crate::present")]
    pub release: Option<String>,
    /// Whether it answered the poll's last ask, as
    /// [`crate::view_list::reached`] reads its entry; None when that
    /// cannot be told.
    #[serde(deserialize_with = "crate::present")]
    pub reachable: Option<bool>,
    /// The second its view list last read, seconds since the epoch; None
    /// while none has. Its age is the reader's, against its own clock.
    #[serde(deserialize_with = "crate::present")]
    pub view_list_at: Option<Seconds>,
    /// The kind of the poll's last failed ask of it, while it lasts, as
    /// its view list entry says.
    #[serde(deserialize_with = "crate::present")]
    pub fault: Option<String>,
    /// The embedded plugins the annex's kept vouched set vouches for, in
    /// the order the set holds them (#2527): what `industry status`
    /// prints beside the release. The read of the set is the command's,
    /// as the view lists are: a missing set, or one that did not read,
    /// gives the empty list, never a guess. It must be there, as every
    /// field is.
    pub plugins: Vec<AnnexPlugin>,
    /// Why the kept vouched set of its pinned release does not read, while
    /// it does not (#2527 A3): a tampered or unreadable set lists no
    /// plugins, and this tells it from a release that embeds none. None
    /// when the set read, when there is none, and when no release is
    /// pinned.
    #[serde(deserialize_with = "crate::present")]
    pub plugins_fault: Option<String>,
    /// Why the workshop, at its last start, kept the annex's door shut
    /// (#3225): it has no key of its own that reads. Or that this is not
    /// known, as the workshop's file on it can't be read. Else left out, so
    /// no other annex's entry changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub door_fault: Option<String>,
}

/// What the loop last read of a factory's adapter (#2506), from the
/// plugin of kind `adapter` inside the `plugins` array of
/// `tehas plugin --json`; the top-level `adapter`, a name, is not read.
/// `read` says how the last ask ended; the rest are the row's own fields,
/// written always and null where that read has none, so a reader tells a
/// field not known from a shape that lacks it, as it does across the view.
/// The shape is closed, as the annex row's. Building until the tehas
/// release that ships the row (`api/status.schema.json`, docs/contract.md,
/// "What is building").
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterRow {
    /// How the last ask of the factory's plugin read ended.
    pub read: AdapterRead,
    /// The release tag of the adapter, while the factory named one.
    #[serde(deserialize_with = "crate::present")]
    pub tag: Option<String>,
    /// The commit the adapter stands at, while the factory named one.
    #[serde(deserialize_with = "crate::present")]
    pub commit: Option<String>,
    /// The sha256 of the adapter's asset, while the factory named one.
    #[serde(deserialize_with = "crate::present")]
    pub asset_sha256: Option<String>,
    /// The sha256 of the adapter's component, while the factory named
    /// one.
    #[serde(deserialize_with = "crate::present")]
    pub component_sha256: Option<String>,
    /// `ready` or `refused`, as the factory says; null while it named no
    /// row. An answer with another word does not read.
    #[serde(deserialize_with = "crate::present")]
    pub state: Option<AdapterState>,
    /// Why the row did not read, while it did not; null otherwise.
    #[serde(deserialize_with = "crate::present")]
    pub why: Option<String>,
}

/// Whether the factory's adapter may run or was refused, as it reported
/// (#2506). The two words tehas prints; a row with another state does not
/// read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AdapterState {
    Ready,
    Refused,
}

impl AdapterState {
    /// The word the view keeps for it.
    pub fn word(self) -> &'static str {
        match self {
            AdapterState::Ready => "ready",
            AdapterState::Refused => "refused",
        }
    }
}

impl From<factory_api::AdapterState> for AdapterState {
    fn from(s: factory_api::AdapterState) -> AdapterState {
        match s {
            factory_api::AdapterState::Ready => AdapterState::Ready,
            factory_api::AdapterState::Refused => AdapterState::Refused,
        }
    }
}

/// How the loop's last ask of a factory's adapter row ended (#2506).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AdapterRead {
    /// The factory named its adapter.
    Row,
    /// The factory answered the read and said it has no adapter row.
    None,
    /// The read did not answer, or the answer did not read: why, in
    /// `why`.
    Unreadable,
    /// The loop has never asked this factory: what a snapshot written
    /// before the field keeps, and what a factory not yet asked keeps.
    #[default]
    #[serde(rename = "not_asked")]
    NotAsked,
}

impl AdapterRow {
    /// The row as the factory named it.
    pub fn row(
        tag: String,
        commit: String,
        asset_sha256: String,
        component_sha256: String,
        state: AdapterState,
    ) -> AdapterRow {
        AdapterRow {
            read: AdapterRead::Row,
            tag: Some(tag),
            commit: Some(commit),
            asset_sha256: Some(asset_sha256),
            component_sha256: Some(component_sha256),
            state: Some(state),
            why: None,
        }
    }

    /// The factory answered the read and said it has no adapter row.
    pub fn no_row() -> AdapterRow {
        AdapterRow {
            read: AdapterRead::None,
            ..Default::default()
        }
    }

    /// The read did not answer, or the answer did not read: why, as the
    /// reader said it, kept as one short line ([`kept_reason`]).
    pub fn unreadable(why: String) -> AdapterRow {
        AdapterRow {
            read: AdapterRead::Unreadable,
            why: Some(kept_reason(&why)),
            ..Default::default()
        }
    }
}

/// The most of a reason an adapter row keeps, in characters: the cap
/// industry puts on the other factory reasons it prints (factory-api's
/// first line of an answer, and tehas's own cap on a reason).
const WHY_MAX: usize = 200;

/// The one place a reason that reaches an adapter row is made fit to keep
/// (#2506): a refused read's message, an answer that does not read, and
/// the loop's own guard on the tag all pass here. The reason is built of
/// what the factory printed, so each character [`crate::view_list::hides_char`]
/// refuses (a control character, a format character, a line or paragraph
/// separator) is shown as its escape, and the line is cut to [`WHY_MAX`]
/// characters, an ellipsis at the end when cut and a quote closed behind it. An escape is one unit: the
/// cut falls between whole shown characters, never inside an escape. No
/// byte of the factory's can then forge a line of `industry status`, of
/// `status.json` or of a log, or make the row any longer.
fn kept_reason(why: &str) -> String {
    let mut shown = String::with_capacity(why.len().min(WHY_MAX * 4));
    let mut count = 0;
    // Where the line is cut if it must be: the end of the last whole shown
    // character that leaves room for the ellipsis and the end of a quote, and
    // whether a quote is open there.
    let (mut cut, mut open) = (0, false);
    let mut inside = false;
    let mut rest = why;
    while let Some(ch) = rest.chars().next() {
        let unit = &rest[..unit_len(rest)];
        rest = &rest[unit.len()..];
        let piece = if crate::view_list::hides_char(ch) {
            ch.escape_default().collect::<String>()
        } else {
            unit.to_owned()
        };
        let n = piece.chars().count();
        if count + n > WHY_MAX {
            shown.truncate(cut);
            shown.push('\u{2026}');
            if open {
                shown.push('"');
            }
            return shown;
        }
        shown.push_str(&piece);
        count += n;
        inside ^= unit == "\"";
        if count + 1 + usize::from(inside) <= WHY_MAX {
            (cut, open) = (shown.len(), inside);
        }
    }
    shown
}

/// How many bytes of `text` its first shown character takes: a backslash goes
/// with what it stands before, as the words of a program come here in quotes
/// with their escapes made.
fn unit_len(text: &str) -> usize {
    let one = |t: &str| t.chars().next().map_or(0, char::len_utf8);
    let Some(after) = text.strip_prefix('\\') else {
        return one(text);
    };
    let escape = after
        .strip_prefix("u{")
        .and_then(|hex| hex.find('}').filter(|end| *end <= 6))
        .map(|end| "u{}".len() + end);
    // One that hides is shown as an escape of its own.
    let next = after.chars().next();
    let plain = next.filter(|c| !crate::view_list::hides_char(*c));
    1 + escape.unwrap_or_else(|| plain.map_or(0, char::len_utf8))
}

/// The events list, read and written one envelope at a time: an envelope
/// that does not read, or names an event this copy does not know, is
/// dropped, so one bad item never refuses the whole view, and an unknown one
/// is never written.
mod events_read {
    use serde::de::IgnoredAny;
    use serde::ser::SerializeSeq;
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::events::{Envelope, Event};

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Item {
        Read(Box<Envelope>),
        Not(IgnoredAny),
    }

    fn known(e: &Envelope) -> bool {
        !matches!(e.event, Event::Unknown)
    }

    // serde's `with` hands the field to this by reference.
    #[allow(clippy::ptr_arg)]
    pub fn serialize<S: Serializer>(events: &Vec<Envelope>, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(None)?;
        for e in events.iter().filter(|e| known(e)) {
            seq.serialize_element(e)?;
        }
        seq.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Envelope>, D::Error> {
        Ok(Vec::<Item>::deserialize(d)?
            .into_iter()
            .filter_map(|i| match i {
                Item::Read(e) if known(&e) => Some(*e),
                _ => None,
            })
            .collect())
    }
}

/// The most events a view carries. The workshop reads the view every 30
/// seconds, and the loop raises a few events a turn, so this covers several
/// turns of every factory.
pub const EVENTS_KEPT: usize = 64;

/// `api` as a reader takes it: [`API`], or an error that names the version.
fn api<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let v = u32::deserialize(d)?;
    if v == API {
        Ok(v)
    } else {
        Err(serde::de::Error::custom(format!(
            "status api {v}, where this reader knows {API}"
        )))
    }
}

impl View {
    /// The view of `snapshot`, with the skills repositories the host's
    /// record names.
    pub fn new(snapshot: Snapshot, skill_repos: Vec<SkillRepo>) -> View {
        let Snapshot {
            at,
            pools,
            liveness,
            alerts,
            features,
            lines,
            disk,
            events,
        } = snapshot;
        View {
            api: API,
            at,
            pools,
            liveness,
            alerts,
            features,
            lines,
            disk,
            skill_repos,
            view_lists: Vec::new(),
            annexes: Vec::new(),
            events,
            apis: crate::SERVED_APIS
                .iter()
                .map(|(api, v)| ((*api).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    /// The events of this view that `before`, the view read last, did not
    /// hold, oldest first. With no view read before, none: what was raised
    /// before the reader watched is not news. An envelope without a source
    /// is never news, since no stream could say whose it is.
    pub fn news(&self, before: Option<&View>) -> Vec<Envelope> {
        let Some(before) = before else {
            return Vec::new();
        };
        let seen: std::collections::BTreeSet<String> =
            before.events.iter().filter_map(crate::events::id).collect();
        self.events
            .iter()
            .filter(|e| crate::events::id(e).is_some_and(|id| !seen.contains(&id)))
            .cloned()
            .collect()
    }
}

/// A repository whose skills are in place, with the commit installed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRepo {
    pub repo: String,
    pub commit: String,
    #[serde(rename = "ref")]
    pub git_ref: String,
    pub skills: Vec<String>,
}

/// The disk guard's hold in the snapshot, with the host it is on. Every
/// field is written, null where it is not known, so a reader can tell a
/// field not known from a snapshot that lacks it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disk {
    /// The host's name as the loop read it, or None when it could not.
    #[serde(deserialize_with = "crate::present")]
    pub host: Option<String>,
    #[serde(flatten)]
    pub hold: crate::disk::Hold,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pool {
    pub name: String,
    pub ceiling: u32,
    pub max_wait: Seconds,
    pub factories: Vec<Factory>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Factory {
    pub name: String,
    pub priority: String,
    /// The tag its `factory.toml` held when the loop read the settings.
    pub tag: String,
    /// What the factory last reported it runs, from `tehas api --json`.
    /// None when it never answered, reports no tag, or reported something
    /// industry will not keep. The answer is only as fresh as the loop's
    /// five-minute question about what the factory runs.
    pub installed: Option<String>,
    pub running: u32,
    /// The allowance; none before the factory's first decision.
    pub cycles: Option<u32>,
    pub plan: Option<bool>,
    pub why: Option<String>,
    /// Seconds held for priority.
    pub held: Seconds,
    /// A slot it could have used went to another factory since its last
    /// start, which is how two factories of one priority take turns.
    /// Default: see [`Snapshot`].
    #[serde(default)]
    pub passed_over: bool,
    /// Issues in line, as its last fresh answer said. None while it did not
    /// answer or answered stale.
    #[serde(default)]
    pub waiting: Option<u32>,
    /// Reported stuck: room, issues in line and every slot it could use,
    /// and no start for longer than the pool's `stuck_after`. Not held:
    /// nothing industry decides keeps it from starting. Default: see
    /// [`Snapshot`].
    #[serde(default)]
    pub stuck: bool,
    /// Seconds with room and issues in line and no start.
    #[serde(default)]
    pub stuck_for: Seconds,
    /// What each issue in line waits on, as the factory says it. Empty
    /// while its tehas does not say: a stuck factory is still reported.
    #[serde(default)]
    pub blockers: Vec<String>,
    /// The last problem logged, while it lasts.
    pub problem: Option<String>,
    /// When its limit was last set.
    pub limit_at: Option<Seconds>,
    /// The note of a person's drain or stop, as the loop read it this
    /// turn: the factory is held on purpose. Default: see [`Snapshot`].
    #[serde(default)]
    pub hold: Option<Hold>,
    /// What the analytics copy needs said: a copy older than seven days,
    /// copies that wait, the warehouse's refusal. None while all is well
    /// or without `[archive]`. Default: see [`Snapshot`].
    #[serde(default)]
    pub analytics: Option<String>,
    /// tehas's release and the pi-rukas version its cycles run, each with
    /// the newest one and whether it is behind, from this turn's fresh
    /// status read. None when the factory did not answer, answered stale or
    /// runs a tehas that does not say; a value it does not know stays
    /// none. Default: see [`Snapshot`].
    #[serde(default)]
    pub versions: Option<factory_api::Versions>,
    /// The alerts that hold, newest first (tehas-industry#470). Default: see
    /// [`Snapshot`].
    #[serde(default)]
    pub alerts: Vec<crate::alerts::Alert>,
    /// Its refresh asks and what holds a refresh (tehas-industry#1042).
    /// Default: see [`Snapshot`].
    #[serde(default)]
    pub refreshes: crate::refreshes::Refreshes,
    /// What the loop last read of this factory's adapter from
    /// `tehas plugin --json` (#2506): the row the factory named, none
    /// when it named none, the reason when the read did not answer, and
    /// not asked when the loop never asked. Building with the plugins,
    /// until the tehas release that ships the row. Default: see
    /// [`Snapshot`].
    #[serde(default)]
    pub adapter: AdapterRow,
}

impl Snapshot {
    /// Give each factory the hold note `read` finds for it.
    pub fn set_holds(&mut self, mut read: impl FnMut(&str) -> Option<Hold>) {
        for f in self.pools.iter_mut().flat_map(|p| &mut p.factories) {
            f.hold = read(&f.name);
        }
    }

    /// Give each factory what `read` says of its analytics copy.
    pub fn set_analytics(&mut self, mut read: impl FnMut(&str) -> Option<String>) {
        for f in self.pools.iter_mut().flat_map(|p| &mut p.factories) {
            f.analytics = read(&f.name);
        }
    }
}
