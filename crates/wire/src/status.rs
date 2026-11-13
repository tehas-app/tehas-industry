//! `industry status --json`: the snapshot the loop writes each turn.

use serde::{Deserialize, Serialize};

use crate::Seconds;
use crate::hold::Hold;
use crate::line;
use crate::liveness;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The turn's clock.
    pub at: Seconds,
    pub pools: Vec<Pool>,
    /// The workshop's parts as the liveness check found them this turn; empty
    /// without `[workshop]`. Default, so a snapshot written before this
    /// existed still reads.
    #[serde(default)]
    pub liveness: Vec<liveness::Part>,
    /// The check's latest changes, oldest first, which the workshop puts in the
    /// chat.
    #[serde(default)]
    pub alerts: Vec<liveness::Alert>,
    /// The optional parts the settings switch on, as
    /// `settings::Settings::features` names them. Default, so a snapshot written
    /// before this existed still reads; empty then says nothing, not that
    /// everything is off.
    #[serde(default)]
    pub features: Vec<String>,
    /// Each factory of `[workshop]` with the line's record its last pass
    /// left. Default, so a snapshot written before this existed still reads.
    #[serde(default)]
    pub lines: Vec<line::Line>,
    /// Whether the disk guard holds every factory, as the loop read its
    /// finding this turn. None from a loop without `--state`. Default, so a
    /// snapshot written before this existed still reads.
    #[serde(default)]
    pub disk: Option<Disk>,
    /// The skills from other repositories the host has in place, as
    /// `industry upgrade` recorded them. The loop does not write them: the
    /// command reads the host's record when it shows the snapshot. Left out
    /// when there are none, so a snapshot without them reads as it did.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skill_repos: Vec<SkillRepo>,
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
    /// Default, so a snapshot written before this existed still reads.
    #[serde(default)]
    pub passed_over: bool,
    /// Issues in line, as its last fresh answer said. None while it did not
    /// answer or answered stale.
    #[serde(default)]
    pub waiting: Option<u32>,
    /// Whether it said it is all-hands, from the same answer.
    #[serde(default)]
    pub all_hands: Option<bool>,
    /// Reported stuck: room, issues in line and every slot it could use,
    /// and no start for longer than the pool's `stuck_after`. Not held:
    /// nothing industry decides keeps it from starting. Default, so a
    /// snapshot written before this existed still reads.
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
    /// turn: the factory is held on purpose. Default, so a snapshot
    /// written before this existed still reads.
    #[serde(default)]
    pub hold: Option<Hold>,
    /// What the analytics copy needs said: a copy older than seven days,
    /// copies that wait, the warehouse's refusal. None while all is well
    /// or without `[archive]`. Default, so a snapshot written before this
    /// existed still reads.
    #[serde(default)]
    pub analytics: Option<String>,
    /// tehas's release and the pi-rukas version its cycles run, each with
    /// the newest one and whether it is behind, from this turn's fresh
    /// status read. None when the factory did not answer, answered stale or
    /// runs a tehas that does not say; a value it does not know stays
    /// none. Default, so a snapshot written before this existed still reads.
    #[serde(default)]
    pub versions: Option<factory_api::Versions>,
    /// The alerts that hold, newest first (tehas-industry#470). Default, so
    /// a snapshot of an older loop still reads.
    #[serde(default)]
    pub alerts: Vec<crate::alerts::Alert>,
    /// Its refresh asks and what holds a refresh (tehas-industry#1042).
    /// Default, so a snapshot of an older loop still reads.
    #[serde(default)]
    pub refreshes: crate::refreshes::Refreshes,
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
