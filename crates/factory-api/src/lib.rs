//! The JSON a tehas factory prints, as industry reads it: `tehas api --json`,
//! `tehas status --json`, `tehas limit --json`, `tehas drain --json` and
//! `tehas history --json`, `tehas panel --json` and `tehas freeze --json`,
//! and the arguments of `tehas limit set`, `tehas history`, `tehas panel`,
//! `tehas freeze` and `tehas thaw`. The shapes are
//! tehas's, in its `docs/specs/2026-10-17-factories.md` and tehas#1145.
//!
//! Every object must say `"api": 1`; anything else is refused, so a factory
//! that speaks another version is never managed by guesswork. Within version
//! 1 tehas only adds fields, so fields this does not know are ignored. A
//! field with no value is left out by tehas; null is accepted as the same.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};

/// The API version industry speaks.
pub const API: u64 = 1;

/// What industry needs a factory to have before it manages it.
pub const NEEDED: [&str; 2] = ["status", "limit"];

#[derive(Debug)]
pub enum Error {
    Json(serde_json::Error),
    /// The factory lacks a feature industry needs.
    Missing(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Json(e) => write!(f, "unreadable factory answer: {e}"),
            Error::Missing(feature) => write!(f, "the factory lacks {feature:?}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

/// `"api": 1`, and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct V1;

impl<'de> Deserialize<'de> for V1 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = u64::deserialize(d)?;
        if v == API {
            Ok(V1)
        } else {
            Err(serde::de::Error::custom(format!(
                "factory API version {v}, industry speaks {API}"
            )))
        }
    }
}

/// `tehas api --json`: what the factory speaks.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Api {
    pub api: V1,
    /// The release tag; none when installed from a checkout with no tag.
    #[serde(default)]
    pub tehas: Option<String>,
    /// The commit; none when not installed from a git checkout.
    #[serde(default)]
    pub commit: Option<String>,
    pub repo: String,
    pub features: Vec<String>,
    /// `TEHAS_MILLWRIGHT_LOGIN`, or none.
    #[serde(default)]
    pub millwright: Option<String>,
    /// The same, as a factory before tehas v0.14.0 names it. `parse` moves
    /// it to `millwright`.
    #[serde(default, rename = "fixer")]
    old_fixer: Option<String>,
}

impl Api {
    pub fn parse(json: &str) -> Result<Self, Error> {
        let mut api: Api = serde_json::from_str(json)?;
        if api.millwright.is_none() {
            api.millwright = api.old_fixer.take();
        }
        Ok(api)
    }

    pub fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }

    /// Refuse a factory that lacks what managing it needs.
    pub fn check_manageable(&self) -> Result<(), Error> {
        match NEEDED.into_iter().find(|f| !self.has(f)) {
            Some(missing) => Err(Error::Missing(missing)),
            None => Ok(()),
        }
    }
}

/// `tehas status --json`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub api: V1,
    /// When the last poll ran.
    pub time: DateTime<Utc>,
    /// Seconds since the last poll.
    pub age: u64,
    /// The last poll is older than ten minutes. Industry then counts the
    /// factory as down.
    pub stale: bool,
    pub state: String,
    pub reasons: Vec<String>,
    pub paused: Paused,
    /// `tehas:all-hands` holds on the control issue. None when the last
    /// snapshot could not read it or is older than ten minutes: the loop
    /// must not read that as false, since a factory in all-hands would then
    /// lose the pool.
    #[serde(default)]
    pub all_hands: Option<bool>,
    pub limit: Limit,
    pub running: Vec<Running>,
    /// None when the last poll could not read the queue.
    #[serde(default)]
    pub demand: Option<Demand>,
    /// None when nothing holds.
    #[serde(default)]
    pub hold: Option<Hold>,
    /// None when no poll reported in ten minutes.
    #[serde(default)]
    pub room: Option<Room>,
    /// What the factory runs and whether it is behind, from tehas v0.25.1
    /// (feature `status-versions`). None from an older tehas, which does not
    /// say.
    #[serde(default)]
    pub versions: Option<Versions>,
}

impl Status {
    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.local || self.paused.label
    }

    /// When the newest running cycle started.
    pub fn last_start(&self) -> Option<DateTime<Utc>> {
        self.running.iter().map(|r| r.since).max()
    }
}

/// `versions` of `status --json`. Each value is none when the factory does
/// not know it: none is never a guess at false or at the current release.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    #[serde(default)]
    pub platform: PlatformVersion,
    #[serde(default)]
    pub rukas: RukasVersion,
}

/// The tehas release the factory runs, the newest one, and whether it is
/// behind that.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformVersion {
    #[serde(default)]
    pub release: Option<String>,
    #[serde(default)]
    pub latest: Option<String>,
    #[serde(default)]
    pub behind: Option<bool>,
}

/// The pi-rukas version the factory's cycles run, the newest one, and
/// whether its image is behind that.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RukasVersion {
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub latest: Option<String>,
    #[serde(default)]
    pub behind: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct Paused {
    pub local: bool,
    pub label: bool,
}

/// The limit a factory holds, in `status --json` and `limit --json`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Limit {
    pub state: LimitState,
    #[serde(default)]
    pub cycles: Option<u32>,
    #[serde(default)]
    pub plan: Option<bool>,
    #[serde(default)]
    pub until: Option<DateTime<Utc>>,
    /// Only in `tehas limit --json`.
    #[serde(default)]
    pub reason: Option<String>,
}

impl Limit {
    /// Set until cleared, by `tehas drain` or by a person. Industry's own
    /// limits always expire, so the loop leaves such a factory alone.
    pub fn lasts(&self) -> bool {
        self.state == LimitState::Ok && self.until.is_none()
    }
}

/// A state industry does not know fails the parse: a new state would be a
/// new meaning, which version 1 does not allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LimitState {
    None,
    Ok,
    Expired,
    Unreadable,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Running {
    pub issue: u64,
    pub since: DateTime<Utc>,
    #[serde(default)]
    pub step: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Demand {
    pub waiting: u32,
    /// Seconds since the first waiting issue was accepted. None when
    /// nothing waits.
    #[serde(default)]
    pub oldest_wait: Option<u64>,
}

/// What holds the factory. `why` is an open list of words; `text` is for a
/// person and is not to be parsed.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Hold {
    pub why: String,
    pub text: String,
}

/// Room left under each of the factory's caps. A cap the last poll did not
/// read is none. tehas prints `cycles` and `maxAwaiting` below 0 when more
/// run or wait than the cap allows; that reads as 0, no room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Room {
    #[serde(default, deserialize_with = "room_at_least_zero")]
    pub cycles: Option<u32>,
    #[serde(default, deserialize_with = "room_at_least_zero")]
    pub max_awaiting: Option<u32>,
    #[serde(default)]
    pub slice: Option<u32>,
    /// Room under the limit: its cycles less those running, 0 when it
    /// expired or cannot be read, none without a limit.
    #[serde(default)]
    pub limit: Option<u32>,
}

fn room_at_least_zero<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    let n = Option::<i64>::deserialize(d)?;
    n.map(|n| u32::try_from(n.max(0)).map_err(serde::de::Error::custom))
        .transpose()
}

impl Room {
    /// The tightest of the factory's own caps, or none when none was
    /// reported. Not the limit: industry sets that, and counting it here
    /// would make a factory it holds look full by its own caps.
    pub fn least(&self) -> Option<u32> {
        [self.cycles, self.max_awaiting, self.slice]
            .into_iter()
            .flatten()
            .min()
    }
}

/// `tehas limit --json`: the limit as `status --json` shows it, with its
/// reason.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct LimitShow {
    pub api: V1,
    #[serde(flatten)]
    pub limit: Limit,
}

impl LimitShow {
    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }
}

/// `tehas drain --json`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Drain {
    pub api: V1,
    /// No cycle runs.
    pub drained: bool,
    /// The issues whose cycles still run.
    pub running: Vec<u64>,
    pub limit: Limit,
}

impl Drain {
    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }
}

/// `tehas limit set`. Always with an expiry: a limit industry stops
/// refreshing must expire, never last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LimitSet {
    pub cycles: u32,
    pub plan: bool,
    /// Seconds until the limit expires; at least 1.
    pub for_seconds: u32,
    pub reason: Option<String>,
}

/// tehas's own cap on a reason.
pub const REASON_MAX: usize = 200;

impl LimitSet {
    /// The arguments after `tehas`. None when they would be refused: no
    /// expiry, or a reason tehas would have to change.
    pub fn args(&self) -> Option<Vec<String>> {
        if self.for_seconds == 0 {
            return None;
        }
        let mut args = vec![
            "limit".to_owned(),
            "set".to_owned(),
            "--cycles".to_owned(),
            self.cycles.to_string(),
            "--plan".to_owned(),
            if self.plan { "on" } else { "off" }.to_owned(),
            "--for".to_owned(),
            self.for_seconds.to_string(),
        ];
        if let Some(reason) = &self.reason {
            let clean = !reason.is_empty()
                && reason.chars().count() <= REASON_MAX
                && !reason.chars().any(char::is_control);
            if !clean {
                return None;
            }
            args.push("--reason".to_owned());
            args.push(reason.clone());
        }
        Some(args)
    }
}

/// Whether `cursor` is the shape tehas accepts for a range: three
/// dash-separated groups of digits, the rule tehas's own `cursor_shaped` in
/// `console/src/export.rs` enforces (read at tehas 0.7.1). This is the one
/// place that rule lives, so the argument builder below and the reader that
/// holds a cursor cannot drift apart when tehas changes it.
pub fn cursor_shaped(cursor: &str) -> bool {
    let group = |g: &str| !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit());
    let parts: Vec<&str> = cursor.split('-').collect();
    parts.len() == 3 && parts.iter().all(|p| group(p))
}

/// The arguments after `tehas` for `tehas history --json --after <cursor>`,
/// the read of the factory's finished cycles (spec
/// `2026-11-03-achievements.md`, "Gate: `factory history <p>`"). The cursor is
/// checked by [`cursor_shaped`] here rather than handed down: tehas reads it as
/// the start of the range it is asked for, so a word that is not one is not a
/// question worth running the factory's tool for. None when `cursor` is not
/// shaped as one.
pub fn history_after(cursor: &str) -> Option<Vec<String>> {
    if cursor_shaped(cursor) {
        return Some(
            ["history", "--json", "--after", cursor]
                .map(str::to_owned)
                .to_vec(),
        );
    }
    None
}

/// The feature a factory lists in `tehas api` when it has `tehas freeze` and
/// `tehas thaw` (host/docs/api.md, "tehas freeze and tehas thaw").
pub const FREEZE: &str = "freeze";

/// `tehas freeze <issue> --json` and `tehas thaw <issue> --json`, which
/// answer the same object. Each answers 0 when there is nothing to do, so
/// what was done is read from these fields, not from the exit.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Freeze {
    pub api: V1,
    pub issue: u64,
    /// The issue has a running cycle. Without one there is nothing to hold.
    pub running: bool,
    /// A freeze is asked of the cycle's watch.
    pub asked: bool,
    /// The watch has paused the cycle's container. After a freeze it turns
    /// true on the watch's next look, and after a thaw false.
    pub frozen: bool,
}

impl Freeze {
    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }
}

/// The arguments after `tehas` for `tehas freeze <issue> --json`. None for
/// issue 0, which is no issue.
pub fn freeze_args(issue: u64) -> Option<Vec<String>> {
    (issue > 0).then(|| vec!["freeze".to_owned(), issue.to_string(), "--json".to_owned()])
}

/// The arguments after `tehas` for `tehas thaw <issue> --json`. None for
/// issue 0, which is no issue.
pub fn thaw_args(issue: u64) -> Option<Vec<String>> {
    (issue > 0).then(|| vec!["thaw".to_owned(), issue.to_string(), "--json".to_owned()])
}

/// How many panels tehas keeps; a fifth `set` is refused.
pub const PANELS_MAX: usize = 4;

/// One entry of `tehas panel --json`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Panel {
    pub id: String,
    pub label: String,
    pub url: String,
}

/// `tehas panel --json`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Panels {
    pub api: V1,
    pub panels: Vec<Panel>,
}

impl Panels {
    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }
}

fn panel_id_ok(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// tehas's rules for a panel URL (`tehas panel`, host/docs/api.md), minus the
/// one it checks against `TEHAS_DOMAIN`, which only the factory knows.
fn panel_url_ok(url: &str) -> bool {
    if url.len() > 512 || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once(':').map_or(authority, |(h, port)| {
        if port.bytes().all(|b| b.is_ascii_digit()) {
            h
        } else {
            authority
        }
    });
    !host.is_empty() && !authority.contains('@')
}

/// `tehas panel set`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelSet {
    pub id: String,
    pub label: String,
    pub url: String,
}

impl PanelSet {
    /// The arguments after `tehas`. None when tehas would refuse a field.
    pub fn args(&self) -> Option<Vec<String>> {
        let label_len = self.label.chars().count();
        let ok = panel_id_ok(&self.id)
            && (1..=24).contains(&label_len)
            && !self.label.chars().any(char::is_control)
            && panel_url_ok(&self.url);
        ok.then(|| {
            [
                "panel",
                "set",
                &self.id,
                "--label",
                &self.label,
                "--url",
                &self.url,
            ]
            .map(str::to_owned)
            .to_vec()
        })
    }
}

/// `tehas panel clear`. None when `id` is not one tehas accepts.
pub fn panel_clear(id: &str) -> Option<Vec<String>> {
    panel_id_ok(id).then(|| ["panel", "clear", id].map(str::to_owned).to_vec())
}
