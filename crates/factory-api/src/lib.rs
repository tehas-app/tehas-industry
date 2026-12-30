//! The JSON a tehas factory prints, as industry reads it: `tehas api --json`,
//! `tehas status --json`, `tehas limit --json`, `tehas drain --json`,
//! `tehas history --json` and `tehas disk --cycles --json`, `tehas order --json` and `tehas
//! host-message list --json`, `tehas start --json`, `tehas plugin skills
//! --json`, and the arguments of
//! `tehas limit set`, `tehas history` (`--after` and `--issue`),
//! `tehas disk --cycles`, `tehas order set`, `tehas
//! host-message`, `tehas start` and `tehas plugin skills`.
//! The shapes are tehas's, in its `docs/specs/2026-10-17-factories.md`,
//! tehas#1145, tehas#1918, tehas#1873 and tehas#1967.
//! [`mcp`] reads the answers of the factory's MCP server,
//! [`settings_rules`] the console's check of the instance settings, and
//! [`disk`] `tehas disk [--full] --json`. [`factory`] is the one way to
//! reach a factory: a handle over a backend, a named method per command.
//! [`session`] reads `tehas session`, a person's sandbox (building), and
//! `fake`, behind its feature, is a fake factory that keeps sessions.
//!
//! Every object must say `"api": 1`; anything else is refused, so a factory
//! that speaks another version is never managed by guesswork. Within version
//! 1 tehas only adds fields, so fields this does not know are ignored. A
//! field with no value is left out by tehas; null is accepted as the same.
//!
//! Within version 1 tehas may also add a value to a word it gives, so every
//! enum here that holds such a word has an arm for a value it does not know,
//! and reads it as that rather than refusing the answer. Each is
//! `#[non_exhaustive]`, so naming a new value later is an addition to this
//! crate, not a change: a reader outside it matches the values it knows and
//! sends the rest down its path for an unknown value.

use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

pub mod disk;
pub mod factory;
pub mod mcp;
pub mod settings_rules;
pub mod store;

pub mod session;

#[cfg(any(test, feature = "fake"))]
pub mod fake;

#[cfg(test)]
mod tests;

/// The API version industry speaks.
pub const API: u64 = 1;

/// The lowest tehas release industry manages. `industry settings check`
/// refuses a factory whose tag is older. Within the supported range a
/// capability is decided by `"api"` and the features below, never by the tag.
/// Industry 2.0 manages tehas 2.0 factories only. The floor is the signed
/// v2.0.0-rc.1: the older prereleases still pause on the tehas:pause label
/// and still require the control-issue setting, and industry 2.0 speaks
/// neither. The prereleases order by stage, alpha before beta before rc,
/// then by number, so this takes rc.1, every later rc, and every release.
pub const LOWEST: &str = "v2.0.0-rc.1";

// Every feature of `tehas api --json` industry reads, in one table. A factory
// that lacks one of [`NEEDED`] is not managed. [`OPTIONAL`] turns on one
// thing where it is used, and a factory without it goes on without that.
// [`PLUGIN_WORDS`] are the plugin fleet's words, in a list of their own:
// neither needed nor optional, as no vendored kit names them yet.
// [`ADAPTER_UPSTREAM`] is in no list: it gates only what the push writes.

/// `tehas status --json`.
pub(crate) const STATUS: &str = "status";
/// `tehas limit` with `--json` and `set`.
pub(crate) const LIMIT: &str = "limit";
/// `tehas history --json`.
pub const HISTORY: &str = "history";
/// `TEHAS_MCP_DASHBOARD_KEYS` in the factory's settings.
pub const MCP_DASHBOARD_KEYS: &str = "mcp-dashboard-keys";
/// `tehas state pack` and `tehas state unpack`, for adopting a factory.
pub const STATE_MOVE: &str = "state-move";
/// `tehas state check --json`, which adopt compares the two sides with.
pub const STORE_CHECK: &str = "state-check";
/// `tehas analytics`.
pub const ANALYTICS: &str = "analytics";
/// `tehasbot clean`, the factory's own cleaner (host/docs/api.md, "tehasbot
/// clean"). The disk guard runs it rather than pruning a factory's Docker
/// itself.
pub const CLEAN: &str = "clean";
/// `tehas disk [--full] --json`, how full the factory's machine is and what
/// fills it (host/docs/api.md, "tehas disk"). [`disk`] reads it.
pub const DISK: &str = "disk";
/// `tehas disk --cycles`, what each running cycle writes (host/docs/api.md,
/// "tehas disk"). First in tehas v0.28.0.
pub const CYCLE_WRITES: &str = "cycle-writes";
/// `tehas order set`, `tehas order` and `tehas order clear` (tehas#1918,
/// v0.29.0): the order ready issues start in. The workshop sends its queue's
/// ranking this way, and has no other.
pub const START_ORDER: &str = "start-order";
/// `tehas host-message` (host/docs/api.md, "tehas host-message", v0.29.0):
/// short messages a host posts for the factory.
pub(crate) const HOST_MESSAGE: &str = "host-message";
/// The release carries its settings rules, and its console checks a value
/// with the factory's own reason (host/docs/api.md, "Settings rules",
/// tehas#1879, v0.29.0). [`settings_rules`] reads them.
pub const SETTINGS_RULES: &str = "settings-rules";
/// `tehas refresh --pr N` asks for the refresh of one pull request
/// (host/docs/api.md, v0.29.0). [`refresh_pr_args`] builds it. Industry
/// schedules every factory's refreshes this way (tehas-industry#1041).
pub(crate) const REFRESH_PR: &str = "refresh-pr";

/// `tehas start <issue>` approves an issue from the host, in place of a
/// `tehas:ready` label (host/docs/api.md, "tehas start", tehas#1967,
/// v0.30.2). [`start_args`] builds it. Industry's millwright starts work
/// this way only, and decides the retries itself (tehas-industry#819), so
/// every factory industry manages has it: the millwright applies no
/// `tehas:ready`.
pub const HOST_START: &str = "host-start";

/// `tehas status --json` lists each open pull request's preview (field
/// `previews`), when the host builds previews. A factory without the
/// feature, or with previews off, leaves the field out, and its tickets
/// show no link to try a change.
pub(crate) const STATUS_PREVIEWS: &str = "status-previews";

/// `tehas answer`: the factory takes a person's answer to the question an
/// issue waits on through the verb (host/docs/api.md, "tehas answer",
/// tehas#2782). [`factory::Factory::answer`] runs it.
pub const ANSWER: &str = "answer";

/// `tehas question`: the factory tells the question an issue waits on and
/// the choices it offers, each in the word `tehas answer` takes
/// (host/docs/api.md, "tehas question", tehas#2830).
/// [`factory::Factory::question`] runs it. It and [`ANSWER`] are tehas
/// 2.0's, and [`NEEDED`]: the workshop answers through them alone.
pub const QUESTION: &str = "question";

/// `tehas plugin` reads `TEHAS_PLUGINS_MAX`, `TEHAS_PLUGINS_OFF` and
/// `TEHAS_PLUGIN_ORIGINS_<NAME>`, and reports `off` and `runs`
/// (plugin spec v2, parts 1 and 4). It no longer promises to take a code
/// approval: a person's yes is in the settings (#3232). Industry's push of the
/// plugin lines needs it in the vendored kit's words ([`kit_words`]), and
/// the gate's approval word needs it in the live factory's `tehas api`. A
/// factory without it is managed all the same, and gets no plugin lines
/// and no approval (spec `2026-12-07-plugin-page.md`, "What industry
/// reads from a factory").
pub const PLUGIN_FLEET: &str = "plugin-fleet";

/// `tehas plugin` takes a signed plugins list through its accept path
/// (plugin spec v2, 4.1): the gate's `factory plugin-list` word hands the
/// accepted list to it, and industry is a carrier, never a trust anchor.
/// A factory without it is managed and is handed no list.
pub const PLUGIN_LIST: &str = "plugin-list";

/// The factory's cycles run on the lean driver, from tehas 2.4 on: it starts no
/// issue whose text has no `pi-spec v1` block, and refreshes no pull request of
/// one. A factory without the word reads the whole text, as before.
pub const LEAN: &str = "lean";

/// What industry needs a factory to have before it manages it. Every tehas
/// from [`LOWEST`] lists them all, and the vendored kit's
/// `api/features.txt` names each (the law
/// `every_needed_word_is_in_the_vendored_features_list` reads that file).
pub const NEEDED: [&str; 16] = [
    STATUS,
    LIMIT,
    START_ORDER,
    HOST_MESSAGE,
    REFRESH_PR,
    HOST_START,
    HISTORY,
    MCP_DASHBOARD_KEYS,
    STATE_MOVE,
    CLEAN,
    DISK,
    CYCLE_WRITES,
    SETTINGS_RULES,
    STATUS_PREVIEWS,
    ANSWER,
    QUESTION,
];

/// What industry uses when a factory has it. [`ANALYTICS`] stays here: tehas
/// 2.0's beta takes its cost and its views out, so industry does not hold
/// a factory to it.
pub const OPTIONAL: [&str; 2] = [ANALYTICS, LEAN];

/// The words of the plugin fleet release, which no released factory sends
/// yet: [`PLUGIN_FLEET`] gates the push of the plugin lines and the gate's
/// approval word, [`PLUGIN_LIST`] the hand over of the accepted list, which
/// industry does not build yet. They
/// are not [`OPTIONAL`]: every word of that list is one the vendored kit
/// names, and the vendored list is held to it.
pub const PLUGIN_WORDS: [&str; 2] = [PLUGIN_FLEET, PLUGIN_LIST];

/// The factory takes `TEHAS_ADAPTER_UPSTREAM` and
/// `TEHAS_ADAPTER_UPSTREAM_SPKI` and reaches the gateway's adapter
/// listener through them (tehas-factory's operator spec, parts 5.2 and
/// 10.4; #1773). Industry's push writes the four lines, the paths of
/// the factory's client certificate and key beside the two named here,
/// only when the vendored kit's words ([`kit_words`]) list this word,
/// never the live factory's `tehas api`: the vendored kit's do, at the
/// tag its PIN names. The listener comes from the host's `[gateway]`, a factory
/// names no upstream of its own, and the lines go only to a factory on
/// a release that takes them, v2.1.0-beta.3 or later. It is
/// in none of [`NEEDED`], [`OPTIONAL`] and [`PLUGIN_WORDS`]: a factory
/// whose words lack it is managed on the App key path.
pub const ADAPTER_UPSTREAM: &str = "adapter-upstream";

/// The vendored kit's `api/features.txt`, the words of the kit's release.
/// A factory's own tag may differ from the kit's, so these are not the
/// live factory's `tehas api` words.
const KIT_FEATURES: &str = include_str!("../../../vendor/tehas/api/features.txt");

/// The words of [`KIT_FEATURES`], in its order. The push (the install, the
/// upgrade and the config check) is held to these, as to the kit's
/// settings rules, and never reads the live factory's `tehas api`: no
/// factory gets a plugin line until industry vendors a kit whose words
/// list [`PLUGIN_FLEET`]. The gate's approval word reads the live api.
pub fn kit_words() -> Vec<&'static str> {
    KIT_FEATURES
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .collect()
}

/// The vendored kit's `api/question.plan.json`: the question an issue waits
/// on, with its three choices, as `tehas question --json` prints it.
const QUESTION_PLAN: &str = include_str!("../../../vendor/tehas/api/question.plan.json");

/// The vendored kit's `api/answer.option.json`: an answer of a chosen
/// option, as `tehas answer --json` prints it.
const ANSWER_OPTION: &str = include_str!("../../../vendor/tehas/api/answer.option.json");

/// The vendored kit's `api/answer.sample.json`: a retry answer, as
/// `tehas answer --json` prints it.
const ANSWER_SAMPLE: &str = include_str!("../../../vendor/tehas/api/answer.sample.json");

/// The text of the vendored kit's `api/question.plan.json`, byte for byte.
/// The factory api contract lives in this crate, so a caller that speaks a
/// factory's question reads the kit's own answer here rather than taking
/// the vendored file into its own tests.
pub fn question_plan() -> &'static str {
    QUESTION_PLAN
}

/// The text of the vendored kit's `api/answer.option.json`, byte for byte,
/// as [`question_plan`] does for its file.
pub fn answer_option() -> &'static str {
    ANSWER_OPTION
}

/// The text of the vendored kit's `api/answer.sample.json`, byte for byte,
/// as [`question_plan`] does for its file.
pub fn answer_sample() -> &'static str {
    ANSWER_SAMPLE
}

#[derive(Debug)]
pub enum Error {
    Json(serde_json::Error),
    /// The factory lacks a feature industry needs.
    Missing(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // The words name what the answer holds.
            Error::Json(e) => {
                let e = bounded::quoted(&e.to_string());
                write!(f, "unreadable factory answer: {e}")
            }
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
pub(crate) struct V1;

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

impl Serialize for V1 {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u64(API)
    }
}

/// Decode what a command printed and read it with `parse`, `shown` naming
/// the command in the reason: the one way a caller that holds only the
/// bytes of a factory's answer takes them into a type, so it never decodes
/// or parses by hand. A caller that runs through the [`factory::Factory`]
/// handle uses its typed methods instead. It bounds nothing: it decodes,
/// trims and parses what the backend gave it, and only the backend's cap
/// on what a run prints limits its size, so a caller that keeps the reason
/// caps it where it keeps it.
pub(crate) fn read_answer<T>(
    shown: &str,
    stdout: &[u8],
    parse: fn(&str) -> Result<T, Error>,
) -> Result<T, String> {
    let text = std::str::from_utf8(stdout).map_err(|_| format!("{shown}: not UTF-8"))?;
    parse(text.trim()).map_err(|e| format!("{shown}: {e}"))
}

/// `tehas api --json`: what the factory speaks.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Api {
    pub(crate) api: V1,
    /// The release tag; none when installed from a checkout with no tag.
    #[serde(default)]
    pub tehas: Option<String>,
    /// The commit; none when not installed from a git checkout.
    #[serde(default)]
    pub(crate) commit: Option<String>,
    pub repo: String,
    pub(crate) features: Vec<String>,
    /// The millwright's login, or none.
    #[serde(default)]
    pub(crate) millwright: Option<String>,
    /// The id of the factory's state store, made once when the store was laid
    /// and kept when it is moved or loaded. None when the store cannot answer.
    #[serde(default)]
    pub store: Option<String>,
}

/// `text` when it is a store's id: hex digits, as tehas makes them.
pub fn store_id(text: &str) -> Option<&str> {
    let id = text.trim();
    let is = (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit());
    is.then_some(id)
}

impl Api {
    /// The factory's store, None when it names none or what it names is no id.
    pub fn store_id(&self) -> Option<&str> {
        store_id(self.store.as_deref()?)
    }

    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }

    /// The object `tehas api --json` printed, read from the bytes it gave:
    /// for a caller that runs the probe itself (a step, a line over ssh)
    /// and holds only them. `shown` is [`factory::shown`] of the command,
    /// and names it in the reason: `{shown}: not UTF-8`, `{shown}: <why>`.
    pub fn read(shown: &str, stdout: &[u8]) -> Result<Api, String> {
        read_answer(shown, stdout, Api::parse)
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
    pub(crate) api: V1,
    /// When the last poll ran.
    pub(crate) time: DateTime<Utc>,
    /// Seconds since the last poll.
    pub age: u64,
    /// The last poll is older than ten minutes. Industry then counts the
    /// factory as down.
    pub stale: bool,
    pub state: String,
    pub reasons: Vec<String>,
    pub paused: Paused,
    pub limit: Limit,
    pub running: Vec<Running>,
    /// Whether `running` holds every cycle that ran, from tehas 2.4. False
    /// where it holds at least those and more may run. None from an older
    /// tehas, and where the factory cannot tell.
    #[serde(default)]
    pub running_known: Option<bool>,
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
    /// The planning turns running now, from tehas v0.25.0. Some empty list
    /// when the field is left out, as by an older tehas: no turn runs. None
    /// when it is there and does not read whole (not a list, null, or one
    /// item that does not read): the turns were not read, which a reader
    /// says as such, never as no turn. A list with the item left out would
    /// say fewer turns run than do. It costs the status nothing, as the
    /// turns are shown to a person and must not cost the loop the factory.
    #[serde(default = "nothing_listed", deserialize_with = "whole_or_unread")]
    pub planning: Option<Vec<Planning>>,
    /// The start order the factory holds, from tehas v0.29.0 (feature
    /// `start-order`), when its health page has it; no order is `{"state":
    /// "none"}`. None from an older tehas, when the page lacks it, or when
    /// the object does not read: it is shown to a person, and the workshop
    /// reads the order back from `tehas order set` itself.
    #[serde(default, deserialize_with = "readable")]
    pub order: Option<Order>,
    /// Each open pull request's preview, newest pull request first, from a
    /// tehas that names the feature [`STATUS_PREVIEWS`]. None when the
    /// factory does not say: an older tehas, or a host with previews off.
    /// None as well when the list does not read whole, since a link to try
    /// a change is shown to a person, and one from a damaged list could be
    /// another change's.
    #[serde(default, deserialize_with = "previews")]
    pub previews: Option<Vec<Preview>>,
    /// What the factory holds for a person, in the factory's order. Every
    /// tehas from [`LOWEST`] on gives the list, so none when the field is
    /// left out, as when it does not read whole: the list was not read.
    #[serde(default, deserialize_with = "whole_or_unread")]
    pub held: Option<Vec<Held>>,
    /// The sandboxes running, from a tehas that names the word
    /// [`session::SESSIONS`] (#1848). Some empty list when the field is left out:
    /// none runs. None when it is there and does not read whole: the
    /// sandboxes were not read, and the loop counts the last ones known,
    /// as it counts a silent factory's cycles.
    #[serde(default = "nothing_listed", deserialize_with = "whole_or_unread")]
    pub sessions: Option<Vec<session::Session>>,
}

impl Status {
    /// Whether [`running`](Status::running) is all that runs: not where the
    /// factory says that more may run, and not in a stale status, which says
    /// nothing of now. A tehas from 2.4 on leaves `running_known` out where it
    /// cannot tell, so its list is not all then. An older one never has the word,
    /// and neither is it asked of a factory that names no release.
    pub fn lists_every_cycle(&self) -> bool {
        !self.stale
            && self
                .running_known
                .unwrap_or_else(|| !self.has_running_known())
    }

    /// Whether the release that the factory runs has the word `runningKnown`.
    fn has_running_known(&self) -> bool {
        let release = self
            .versions
            .as_ref()
            .and_then(|v| v.platform.release.as_deref());
        let numbers = release.and_then(|r| {
            let mut parts = r.strip_prefix('v')?.split('.').map(str::parse::<u64>);
            Some((parts.next()?.ok()?, parts.next()?.ok()?))
        });
        numbers.is_some_and(|n| n >= (2, 4))
    }

    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }

    /// What `tehas status --json` printed, read from the bytes it gave,
    /// `shown` naming the command in the reason: for a caller that runs
    /// the command itself and holds only the bytes. Its siblings on the
    /// handle, [`factory::Factory::status_read`] and
    /// [`factory::Factory::status_read_any`], run the command as well.
    pub fn read(shown: &str, stdout: &[u8]) -> Result<Status, String> {
        read_answer(shown, stdout, Status::parse)
    }

    /// The host's pause flag is the only pause switch: tehas 2.0 does not
    /// pause on the tehas:pause label, so the label field is parsed and
    /// never consulted.
    pub fn is_paused(&self) -> bool {
        self.paused.local
    }

    /// When the newest running cycle started. None when no running cycle
    /// says when it started.
    pub fn last_start(&self) -> Option<DateTime<Utc>> {
        self.running.iter().filter_map(|r| r.since).max()
    }

    /// When the health file was written: at the dispatcher's last poll, or
    /// when a cycle last ended. What the status says is as of then.
    pub fn time(&self) -> DateTime<Utc> {
        self.time
    }
}

/// `versions` of `status --json`. Each value is none when the factory does
/// not know it: none is never a guess at false or at the current release.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    #[serde(default)]
    pub platform: PlatformVersion,
    // tehas 2.1 names it `harness` (and adds fields and a `manager` that are
    // not read); a status that gives both keys is refused as a duplicate.
    #[serde(default, alias = "harness")]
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
    /// A tehas that holds no label pause may leave the field out; absent reads as not paused.
    #[serde(default)]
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

/// The state of a limit. One industry does not know is [`LimitState::Unknown`]:
/// a reader leaves such a factory alone, as one held until cleared, and
/// never reads it as a limit it may replace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum LimitState {
    None,
    Ok,
    Expired,
    Unreadable,
    /// A state tehas names that industry does not know.
    #[serde(other)]
    Unknown,
}

/// A limit's state that industry knows: [`LimitState`] without `Unknown`.
/// The one list of the known states. The loop leaves alone a factory whose
/// limit is not one of these, and the events write only these. A state tehas
/// adds reads as `Unknown` until it is named here too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KnownLimitState {
    None,
    Ok,
    Expired,
    Unreadable,
}

impl TryFrom<LimitState> for KnownLimitState {
    type Error = LimitState;

    /// The known state, or the state back when industry does not know it.
    fn try_from(state: LimitState) -> Result<Self, LimitState> {
        match state {
            LimitState::None => Ok(KnownLimitState::None),
            LimitState::Ok => Ok(KnownLimitState::Ok),
            LimitState::Expired => Ok(KnownLimitState::Expired),
            LimitState::Unreadable => Ok(KnownLimitState::Unreadable),
            other => Err(other),
        }
    }
}

/// One running cycle. Where its step is (`step` to `step_since`) comes under
/// `progress` ([`hoist_progress`]), each field left out until the driver
/// says it. Those five
/// are shown to a person and never steer the loop, so one that does not read
/// is none rather than a refused status: a damaged step count must not cost
/// the loop the factory.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase")]
pub struct Running {
    pub issue: u64,
    /// When the cycle started. The schema lets the factory print null for
    /// a running cycle whose start it cannot read: that cycle is one
    /// running with no age, not a status that does not read, and its age
    /// shows as unknown (tehas-industry#2838).
    #[serde(default, deserialize_with = "readable")]
    pub since: Option<DateTime<Utc>>,
    #[serde(default)]
    pub step: Option<String>,
    /// The step the cycle is on, from 1.
    #[serde(default, deserialize_with = "count")]
    pub step_number: Option<u32>,
    /// How many steps the cycle has.
    #[serde(default, deserialize_with = "count")]
    pub step_total: Option<u32>,
    /// The round of a step that has run before in this cycle.
    #[serde(default, deserialize_with = "count")]
    pub round: Option<u32>,
    /// The most rounds the step may run, when the driver gives a limit.
    #[serde(default, deserialize_with = "count")]
    pub round_limit: Option<u32>,
    /// When the step started.
    #[serde(default, deserialize_with = "readable")]
    pub step_since: Option<DateTime<Utc>>,
    /// The cycle's id, `<issue>-<attempt>`, the one its history line will
    /// carry (feature `cycle-ids`).
    #[serde(default, deserialize_with = "readable")]
    pub cycle: Option<String>,
    /// How it started.
    #[serde(default, deserialize_with = "readable")]
    pub how: Option<How>,
    /// Who asked for it; none for a cycle run by hand.
    #[serde(default, deserialize_with = "readable")]
    pub by: Option<String>,
}

impl<'de> Deserialize<'de> for Running {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = hoist_progress(Value::deserialize(d)?, &RUNNING_PROGRESS);
        Running::deserialize(v).map_err(serde::de::Error::custom)
    }
}

/// The fields of a running cycle's `progress`.
const RUNNING_PROGRESS: [&str; 6] = [
    "step",
    "stepNumber",
    "stepTotal",
    "round",
    "roundLimit",
    "stepSince",
];

/// The fields of a history line's `progress`.
const CYCLE_PROGRESS: [&str; 4] = ["step", "stepNumber", "stepTotal", "round"];

/// A running cycle or a line of history with the `fields` of its `progress`
/// object at its top, where these structs keep them. Only `progress` gives
/// them: one of `fields` at the top is dropped, and anything else in
/// `progress` is left out. Every other field at the top, such as `cap`,
/// stays as it is.
fn hoist_progress(mut v: Value, fields: &[&str]) -> Value {
    if let Some(item) = v.as_object_mut() {
        let progress = item.remove("progress");
        item.retain(|k, _| !fields.contains(&k.as_str()));
        if let Some(Value::Object(progress)) = progress {
            for (k, field) in progress {
                if fields.contains(&k.as_str()) {
                    item.insert(k, field);
                }
            }
        }
    }
    v
}

/// One planning turn running now. tehas gives a turn no limit.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Planning {
    pub issue: u64,
    /// Its number in the session, from 1.
    #[serde(deserialize_with = "count_needed")]
    pub turn: u32,
    #[serde(default, deserialize_with = "readable")]
    pub since: Option<DateTime<Utc>>,
}

/// One issue the factory holds for a person, as `status --json` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Held {
    pub issue: std::num::NonZeroU64,
    /// The factory's own word. The list of words is open.
    pub why: String,
    pub text: String,
    /// What ends it, in the factory's words.
    pub clear: String,
}

/// The word of a preview that is up, the only state whose `url` is given.
pub(crate) const PREVIEW_SERVING: &str = "serving";

/// The longest preview state word or address read. tehas's are far
/// shorter; anything longer is not one of its.
const PREVIEW_WORD_MAX: usize = 64;
const PREVIEW_URL_MAX: usize = 2048;

/// One pull request's preview, as `status --json` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Preview {
    /// The pull request's number.
    pub number: u64,
    /// The preview's own word, such as `building` or [`PREVIEW_SERVING`].
    /// The list of words is open.
    pub state: String,
    /// Its `https://` address, given only while it is [`PREVIEW_SERVING`].
    pub url: Option<String>,
}

impl Preview {
    /// One item of the list, or none when it is not one as tehas writes it:
    /// a number from 1, a state word, and an address exactly while the
    /// preview serves.
    fn read(v: &Value) -> Option<Preview> {
        let number = v.get("number")?.as_u64().filter(|n| *n >= 1)?;
        let state = v.get("state")?.as_str()?;
        let word = !state.is_empty()
            && state.len() <= PREVIEW_WORD_MAX
            && state
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !word {
            return None;
        }
        let url = match v.get("url") {
            None | Some(Value::Null) => None,
            Some(u) => Some(u.as_str()?),
        };
        let url = match (state == PREVIEW_SERVING, url) {
            (true, Some(u)) => Some(preview_url(u)?.to_owned()),
            (false, None) => None,
            _ => return None,
        };
        Some(Preview {
            number,
            state: state.to_owned(),
            url,
        })
    }
}

/// `u` when it is an `https://` address with a host and nothing in it that
/// a page could take for more than an address.
fn preview_url(u: &str) -> Option<&str> {
    let rest = u.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let clean = u.len() <= PREVIEW_URL_MAX
        && u.bytes().all(|b| b.is_ascii_graphic())
        && !u
            .bytes()
            .any(|b| matches!(b, b'"' | b'\'' | b'<' | b'>' | b'\\' | b'`'))
        && !host.is_empty()
        && !host.contains('@');
    clean.then_some(u)
}

/// `previews` of `status --json`: every item read, or none. A list with one
/// item that does not read, or with one pull request twice, is not used at
/// all. It costs the status nothing, as a damaged field shown to a person
/// must not cost the loop the factory.
fn previews<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<Preview>>, D::Error> {
    let Some(got) = whole_or_unread::<D, WholePreview>(d)? else {
        return Ok(None);
    };
    // One pull request twice is as damaged a list as one item that does
    // not: the same change would stand under two names.
    let mut seen = std::collections::BTreeSet::new();
    if !got.iter().all(|p| seen.insert(p.0.number)) {
        return Ok(None);
    }
    Ok(Some(got.into_iter().map(|p| p.0).collect()))
}

/// A [`Preview`] read by [`Preview::read`], as an item of [`whole_or_unread`]:
/// an item that is not a preview as tehas writes it makes the list not
/// read, so the list is read whole or not at all.
struct WholePreview(Preview);

impl<'de> Deserialize<'de> for WholePreview {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        Preview::read(&v)
            .map(WholePreview)
            .ok_or_else(|| serde::de::Error::custom("not a preview as tehas writes it"))
    }
}

/// A value that reads as `T`, or none: for a field shown to a person, where
/// one that does not read is left out, never guessed.
fn readable<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    let v = Option::<Value>::deserialize(d)?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok()))
}

/// The same for a field a decision rests on, where a damaged one left out
/// would let an older or a neighbouring value pass for it: none when the
/// server gives no value (a null, like `count`'s), and the value when it
/// reads; a value that is there and does not read is an error. A field
/// left out is the caller's `default`, never this.
fn readable_needed<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    d: D,
) -> Result<Option<T>, D::Error> {
    match Option::<Value>::deserialize(d)? {
        None => Ok(None),
        Some(v) => serde_json::from_value(v)
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

/// A count from 1, as tehas gives a step, a round or a turn; none when it
/// is not one.
fn count<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    Ok(readable::<D, u32>(d)?.filter(|n| *n >= 1))
}

/// A number from 1, as an issue's or a change's: none when it is not one.
fn number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    Ok(readable::<D, u64>(d)?.filter(|n| *n >= 1))
}

/// The same for a count the item cannot do without: the item does not read.
fn count_needed<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    count(d)?.ok_or_else(|| serde::de::Error::custom("not a count from 1"))
}

/// A list whose every item reads as `T`. An item that does not, or a value
/// that is not a list, null among them, makes the whole answer unreadable:
/// a list with an item left out would pass for the factory's whole answer.
/// A field left out is the caller's `#[serde(default)]`, never this.
fn readable_items<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    let Value::Array(items) = Value::deserialize(d)? else {
        return Err(serde::de::Error::custom("not a list"));
    };
    items
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            serde_json::from_value(v)
                .map_err(|e| serde::de::Error::custom(format!("item {i} does not read: {e}")))
        })
        .collect()
}

/// A list a field left out stands for: nothing listed.
pub(crate) fn nothing_listed<T>() -> Option<Vec<T>> {
    Some(Vec::new())
}

/// A list whose every item reads as `T`, or none, for a list shown to a
/// person: a value that is not a list, null among them, or one with an item
/// that does not read is not read, and the rest of the answer still reads.
/// A field left out is the caller's `default`, never this.
pub(crate) fn whole_or_unread<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    d: D,
) -> Result<Option<Vec<T>>, D::Error> {
    let Value::Array(items) = Value::deserialize(d)? else {
        return Ok(None);
    };
    Ok(items
        .into_iter()
        .map(serde_json::from_value)
        .collect::<Result<_, _>>()
        .ok())
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Demand {
    pub waiting: u32,
    /// Seconds since the first waiting issue was accepted. None when
    /// nothing waits.
    #[serde(default)]
    pub(crate) oldest_wait: Option<u64>,
    /// Why the factory holds a refresh it was asked for, for a person. None
    /// when nothing holds one.
    #[serde(default)]
    pub refresh_hold: Option<String>,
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
    /// Slots of the slice the refresh lane keeps, which a cycle cannot take.
    #[serde(default)]
    pub refreshes: Option<u32>,
    #[serde(default, deserialize_with = "room_at_least_zero")]
    pub(crate) max_awaiting: Option<u32>,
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
    pub(crate) api: V1,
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
    pub(crate) api: V1,
    /// No cycle runs.
    pub drained: bool,
    /// The issues whose cycles still run.
    pub running: Vec<u64>,
    pub(crate) limit: Limit,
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
pub(crate) const REASON_MAX: usize = 200;

impl LimitSet {
    /// The arguments after `tehas`. None when they would be refused: no
    /// expiry, or a reason tehas would have to change. Internal since 2.0:
    /// a caller sets a limit through `factory::Factory::limit_set`.
    pub(crate) fn args(&self) -> Option<Vec<String>> {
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
            if !reason_clean(reason) {
                return None;
            }
            args.push("--reason".to_owned());
            args.push(reason.clone());
        }
        Some(args)
    }
}

/// The subcommand of the start order: `tehas order`, `tehas order set` and
/// `tehas order clear`.
pub(crate) const ORDER: &str = "order";

/// The most issues `tehas order set` takes.
pub const ORDER_MAX: usize = 200;

/// The longest `--for` tehas takes for an order, in seconds.
pub(crate) const ORDER_FOR_MAX: u32 = 999_999_999;

/// `tehas order set`: the whole order ready issues start in. Without
/// `--for` the factory keeps it on disk until it is replaced or cleared, so
/// it survives a restart of the factory or of industry's host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderSet {
    /// In the order they should start: distinct, each from 1 to
    /// [`ISSUE_MAX`], at most [`ORDER_MAX`]. Empty with `only` starts no
    /// ready issue.
    pub issues: Vec<u64>,
    /// Ready issues not in the order wait (`--only`).
    pub only: bool,
    /// Seconds until the order expires, from 1 to [`ORDER_FOR_MAX`]; none
    /// for an order that lasts until it is replaced or cleared.
    pub for_seconds: Option<u32>,
    pub reason: Option<String>,
}

impl OrderSet {
    /// The arguments after `tehas`, without `--json`. None when tehas would
    /// refuse them: too many issues, one that is not an issue number, a repeat, an expiry of 0 or one too
    /// long, or a reason tehas would have to change.
    pub fn args(&self) -> Option<Vec<String>> {
        if self.issues.len() > ORDER_MAX {
            return None;
        }
        if self
            .for_seconds
            .is_some_and(|s| !(1..=ORDER_FOR_MAX).contains(&s))
        {
            return None;
        }
        let mut seen = std::collections::BTreeSet::new();
        if !self
            .issues
            .iter()
            .all(|n| (1..=ISSUE_MAX).contains(n) && seen.insert(*n))
        {
            return None;
        }
        let list: Vec<String> = self.issues.iter().map(u64::to_string).collect();
        let mut args = vec![
            ORDER.to_owned(),
            "set".to_owned(),
            "--issues".to_owned(),
            list.join(","),
        ];
        if self.only {
            args.push("--only".to_owned());
        }
        if let Some(s) = self.for_seconds {
            args.push("--for".to_owned());
            args.push(s.to_string());
        }
        if let Some(reason) = &self.reason {
            if !reason_clean(reason) {
                return None;
            }
            args.push("--reason".to_owned());
            args.push(reason.clone());
        }
        Some(args)
    }
}

/// The issues of an `--issues` list as `tehas order set` takes it: numbers
/// as the ticket pages take them (digits, no leading zero, at most nine),
/// comma-separated with no spaces, distinct, at most [`ORDER_MAX`]. The
/// empty word is the empty list. None for anything else.
pub fn issue_list(list: &str) -> Option<Vec<u64>> {
    if list.is_empty() {
        return Some(Vec::new());
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for word in list.split(',') {
        let digits = (1..=9).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_digit());
        if !digits || word.starts_with('0') {
            return None;
        }
        let n: u64 = word.parse().ok()?;
        if !seen.insert(n) {
            return None;
        }
        out.push(n);
    }
    (out.len() <= ORDER_MAX).then_some(out)
}

/// The arguments after `tehas` for `tehas order clear --json`.
pub(crate) fn order_clear() -> Vec<String> {
    [ORDER, "clear", "--json"].map(str::to_owned).to_vec()
}

/// The arguments after `tehas` for `tehas order --json`.
pub(crate) fn order_show() -> Vec<String> {
    [ORDER, "--json"].map(str::to_owned).to_vec()
}

/// What state the start order is in. One industry does not know is
/// [`OrderState::Unknown`], which never confirms an order set or cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum OrderState {
    /// No order: the factory starts by its own rule.
    None,
    Ok,
    /// Past its `until`: the factory starts by its own rule.
    Expired,
    /// The factory cannot read its order file, and starts by its own rule.
    Unreadable,
    /// A state tehas names that industry does not know.
    #[serde(other)]
    Unknown,
}

/// The start order, as `tehas order --json` shows it and as the `order`
/// object of `tehas status --json` does, which leaves out `api`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Order {
    pub state: OrderState,
    /// Empty when there is no order.
    #[serde(default)]
    pub issues: Vec<u64>,
    /// Always there when the state is ok or expired.
    #[serde(default)]
    pub only: Option<bool>,
    /// None when the order was set without an expiry, as industry sets it.
    #[serde(default)]
    pub(crate) until: Option<DateTime<Utc>>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// `tehas order --json`, `tehas order set --json` and `tehas order clear
/// --json`, which answer the same object.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct OrderShow {
    pub(crate) api: V1,
    #[serde(flatten)]
    pub order: Order,
}

impl OrderShow {
    pub fn parse(json: &str) -> Result<Self, Error> {
        let shown: OrderShow = serde_json::from_str(json)?;
        let o = &shown.order;
        // tehas always says `only` of an order it holds: an answer without
        // it is not one this version gives.
        if matches!(o.state, OrderState::Ok | OrderState::Expired) && o.only.is_none() {
            return Err(Error::Json(serde::de::Error::custom(
                "an order with no \"only\"",
            )));
        }
        Ok(shown)
    }

    /// Whether the factory holds what `set` asked for: the same issues in
    /// the same order, and the same `--only`.
    pub fn holds(&self, set: &OrderSet) -> bool {
        self.order.state == OrderState::Ok
            && self.order.issues == set.issues
            && self.order.only == Some(set.only)
    }
}

/// Whether tehas takes `reason` as it is: one line, not empty, at most
/// [`REASON_MAX`] characters.
fn reason_clean(reason: &str) -> bool {
    !reason.is_empty()
        && reason.chars().count() <= REASON_MAX
        && !reason.chars().any(char::is_control)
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

/// The place of a history line in the order the store wrote it: the last
/// part of its cursor, one number across cycles and planning turns. None for
/// a cursor [`cursor_shaped`] refuses.
pub fn cursor_seq(cursor: &str) -> Option<u64> {
    if !cursor_shaped(cursor) {
        return None;
    }
    cursor.rsplit('-').next()?.parse().ok()
}

/// The arguments after `tehas` for `tehas history --json --after <cursor>`,
/// the read of the factory's finished cycles. The cursor is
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

/// The largest issue number factory-api sends to tehas: nine digits, as the
/// ticket pages take them.
pub const ISSUE_MAX: u64 = 999_999_999;

/// The arguments after `tehas` for `tehas history --json --issue <n>`: one
/// issue's lines, from its cycles and its planning turns together. None for
/// 0 or a number past [`ISSUE_MAX`].
pub(crate) fn history_issue(n: u64) -> Option<Vec<String>> {
    (1..=ISSUE_MAX).contains(&n).then(|| {
        vec![
            "history".to_owned(),
            "--json".to_owned(),
            "--issue".to_owned(),
            n.to_string(),
        ]
    })
}

/// A chat host a plugin's skill can be granted to (tehas
/// `docs/specs/2026-11-21-plugins-v2-chats.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChatHost {
    Obeya,
    Wizard,
    Assistant,
}

impl ChatHost {
    /// The word tehas takes and prints for it.
    pub fn word(self) -> &'static str {
        match self {
            ChatHost::Obeya => "obeya",
            ChatHost::Wizard => "wizard",
            ChatHost::Assistant => "assistant",
        }
    }

    /// The host `word` names; None for any other word.
    pub fn from_word(word: &str) -> Option<ChatHost> {
        [ChatHost::Obeya, ChatHost::Wizard, ChatHost::Assistant]
            .into_iter()
            .find(|c| c.word() == word)
    }
}

/// The arguments after `tehas` for `tehas plugin skills --chat <c> --json`.
pub fn plugin_skills_args(chat: ChatHost) -> Vec<String> {
    ["plugin", "skills", "--chat", chat.word(), "--json"]
        .map(str::to_owned)
        .to_vec()
}

/// What `tehas plugin skills --chat <c> --json` prints: the skills of the
/// factory's ready plugins granted to that chat host (tehas
/// `api/plugin-skills.schema.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSkills {
    pub(crate) api: V1,
    /// The host's word, as tehas printed it.
    pub chat: String,
    pub skills: Vec<Skill>,
    /// Fields tehas adds within 2.x, passed on as tehas printed them: the
    /// skills routes promise their readers new optional fields as they come.
    #[serde(flatten)]
    pub(crate) more: serde_json::Map<String, Value>,
}

/// One skill of a plugin, at the plugin's pin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skill {
    pub plugin: String,
    pub label: String,
    pub commit: String,
    pub id: String,
    pub about: String,
    pub chats: Vec<String>,
    pub text: String,
    pub sha256: String,
    /// Fields tehas adds within 2.x, passed on as tehas printed them.
    #[serde(flatten)]
    pub(crate) more: serde_json::Map<String, Value>,
}

impl PluginSkills {
    /// No skills for `chat`: what a factory without plugins has.
    pub fn none(chat: ChatHost) -> PluginSkills {
        PluginSkills {
            api: V1,
            chat: chat.word().to_owned(),
            skills: Vec::new(),
            more: serde_json::Map::new(),
        }
    }

    /// What `tehas plugin skills --chat <chat> --json` said, from its exit
    /// status and what it printed. 78 (the feature is off) and 64 (a tehas
    /// too old to know the command) are no skills, the normal case. Any
    /// other exit, an answer that does not read, or one for another host is
    /// a read that failed.
    pub fn from_exit(code: i32, stdout: &str, chat: ChatHost) -> Result<PluginSkills, String> {
        match code {
            0 => {
                let s: PluginSkills =
                    serde_json::from_str(stdout).map_err(|e| Error::from(e).to_string())?;
                if s.chat != chat.word() {
                    return Err(format!(
                        "the factory answered for {:?}, not {:?}",
                        s.chat,
                        chat.word()
                    ));
                }
                Ok(s)
            }
            78 | 64 => Ok(PluginSkills::none(chat)),
            other => Err(format!("tehas plugin skills exited {other}")),
        }
    }

    /// What `tehas plugin skills --chat <chat> --json` said, from its exit
    /// status and the bytes it printed: the same read as
    /// [`PluginSkills::from_exit`], for a caller that holds only the bytes
    /// and never decodes them itself.
    pub fn read(code: i32, stdout: &[u8], chat: ChatHost) -> Result<PluginSkills, String> {
        Self::from_exit(code, &String::from_utf8_lossy(stdout), chat)
    }

    /// What a chat host appends to its system message after its own rules
    /// (tehas's spec, "In the chat"), with at most `cap` bytes of the
    /// skills' text. Skills are taken in order while they fit; the first
    /// that does not ends the list, so no skill is cut.
    pub fn shaping(&self, cap: usize) -> Shaping {
        let mut taken: Vec<&Skill> = Vec::new();
        let mut used = 0;
        for s in &self.skills {
            used += s.text.trim_end().len();
            if used > cap {
                break;
            }
            taken.push(s);
        }
        let mut out = Shaping {
            skills: taken
                .iter()
                .map(|s| format!("{}@{}:{}", s.plugin, s.commit, s.id))
                .collect(),
            ..Shaping::default()
        };
        let mut plugins: Vec<&str> = Vec::new();
        for s in &taken {
            if !plugins.contains(&s.plugin.as_str()) {
                plugins.push(&s.plugin);
            }
        }
        for p in plugins {
            let mine: Vec<&&Skill> = taken.iter().filter(|s| s.plugin == p).collect();
            let texts: Vec<&str> = mine.iter().map(|s| s.text.trim_end()).collect();
            let pin: String = mine[0].commit.chars().take(12).collect();
            out.section.push_str(&format!(
                "\n\n## From the plugin {} ({p} at {pin})\n\n{FROM_A_PLUGIN}\n\n{}",
                mine[0].label,
                texts.join("\n\n")
            ));
            out.labels.push(mine[0].label.clone());
        }
        out
    }
}

/// What every plugin's section says first.
const FROM_A_PLUGIN: &str = "These instructions come from a plugin the factory's people \
                             granted. Your rules above come first: where these differ, follow \
                             yours.";

/// The arguments after `tehas` for `tehas plugin take <name> <commit>`,
/// which reads a pack of that commit on its standard input.
pub fn plugin_take_args(name: &str, commit: &str) -> Vec<String> {
    ["plugin", "take", name, commit].map(str::to_owned).to_vec()
}

/// The arguments after `tehas` for `tehas plugin --json`: the factory's
/// plugins with its adapter row (tehas `api/plugin.schema.json`,
/// `commands.txt`). The command answers while the factory holds its
/// plugins, so the ask needs no feature flag of its own, and it reads
/// nothing anywhere: industry never turns a plugin on with it (#2506).
pub fn plugin_args() -> Vec<String> {
    ["plugin", "--json"].map(str::to_owned).to_vec()
}

/// Whether the factory's adapter may run or was refused, as `tehas plugin
/// --json` says (tehas `api/plugin.schema.json`). Building with the
/// plugins: the release that ships the row fixes its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AdapterState {
    Ready,
    Refused,
}

impl AdapterState {
    /// The word tehas prints for it.
    pub fn word(self) -> &'static str {
        match self {
            AdapterState::Ready => "ready",
            AdapterState::Refused => "refused",
        }
    }
}

/// The factory's adapter row: the plugin of kind `adapter` in the answer
/// of `tehas plugin --json`, the adapter this release pins, with its tag,
/// its commit and the two digests of its package (tehas
/// `api/plugin.schema.json`, shipped by the vendored kit). A field
/// kept here that is missing or of another form is a row that does not
/// read; a field tehas adds is passed over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AdapterRow {
    /// The marker tehas prints on the row. Kept to the crate: the row is
    /// the plugin that says `adapter`, and industry has no other use for
    /// the word.
    pub(crate) kind: String,
    /// The release tag of the adapter, as the factory names it.
    pub tag: String,
    /// The commit the adapter stands at: forty lower hex characters.
    pub commit: String,
    /// The sha256 of the adapter's asset: sixty-four lower hex characters.
    pub asset_sha256: String,
    /// The sha256 of the adapter's component: sixty-four lower hex
    /// characters.
    pub component_sha256: String,
    /// Whether it may run.
    pub state: AdapterState,
}

/// The answer of `tehas plugin --json`, read for its adapter row alone:
/// the row is the plugin of kind `adapter`, and the plugins beside it are
/// not read: what they print of their pins and grants says nothing of the
/// row. The top-level `adapter`, the name of the adapter the release's
/// selector picks, is not read either: the row itself answers whether the
/// adapter may run, whichever name the pick prints.
#[derive(Deserialize)]
struct PluginAnswer {
    api: V1,
    #[serde(default)]
    plugins: Vec<serde_json::Value>,
}

/// One answer's adapter row, the fields of it that [`AdapterRow`] keeps. What
/// else the row holds is passed over: a later tehas may add a field, and the
/// row says the same without it.
#[derive(Deserialize)]
struct AdapterEntry {
    kind: String,
    commit: Option<String>,
    tag: Option<String>,
    asset_sha256: Option<String>,
    component_sha256: Option<String>,
    state: AdapterState,
}

/// Whether `s` is exactly `n` lower hex characters: the shape tehas's own
/// schema holds its commit and its digests to.
fn lower_hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A reason an answer does not read, kept in the one error type every
/// reader of a factory's answer gives back.
fn does_not_read(why: impl std::fmt::Display) -> Error {
    Error::Json(<serde_json::Error as serde::de::Error>::custom(
        why.to_string(),
    ))
}

impl AdapterRow {
    /// `tehas plugin --json` read for its adapter row: Some for the row,
    /// None when the factory reports none (no plugin of kind `adapter`),
    /// and the words that say what does not read. The row of an unknown
    /// state, with an empty tag or one of whitespace alone, with a null or
    /// absent tag (a pin the factory cannot read), with a pin or a digest
    /// that is no lower hex, is a row that does not read. A plugin that is not of the
    /// adapter kind is not the row.
    /// The exit is the handle's to say: see
    /// [`factory::Factory::plugin_read`].
    pub fn parse(json: &str) -> Result<Option<AdapterRow>, Error> {
        // The version is read first: an answer of another one is no
        // answer, whatever else it prints. V1 refused any other, and only
        // the row is taken past it.
        let PluginAnswer { api: _v1, plugins } = serde_json::from_str(json)?;
        // The row is the plugin the answer says `adapter`; a plugin of
        // another kind is one of the plugins, not the row.
        let Some(entry) = plugins
            .into_iter()
            .find(|p| p.get("kind").and_then(serde_json::Value::as_str) == Some("adapter"))
        else {
            return Ok(None);
        };
        let entry: AdapterEntry = serde_json::from_value(entry)?;
        let row = AdapterRow {
            kind: entry.kind,
            tag: entry.tag.unwrap_or_default(),
            commit: entry.commit.unwrap_or_default(),
            asset_sha256: entry.asset_sha256.unwrap_or_default(),
            component_sha256: entry.component_sha256.unwrap_or_default(),
            state: entry.state,
        };
        if row.tag.trim().is_empty() {
            return Err(does_not_read("the adapter row names no tag"));
        }
        for (field, value, n) in [
            ("commit", &row.commit, 40),
            ("asset digest", &row.asset_sha256, 64),
            ("component digest", &row.component_sha256, 64),
        ] {
            if !lower_hex(value, n) {
                return Err(does_not_read(format!(
                    "the adapter {field} {value:?} is not {n} lower hex characters"
                )));
            }
        }
        Ok(Some(row))
    }

    /// The adapter row of the bytes `tehas plugin --json` printed, `shown`
    /// naming the command in the reason: the same read as
    /// [`AdapterRow::parse`], for a caller that holds only the bytes.
    pub fn read(shown: &str, stdout: &[u8]) -> Result<Option<AdapterRow>, String> {
        read_answer(shown, stdout, AdapterRow::parse)
    }
}

/// A plugin that is in force on a factory: one that `tehas plugin --json`
/// says is ready, the adapter aside, or that is switched off for now.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RunningPlugin {
    pub name: String,
    #[serde(rename = "url")]
    pub repo: String,
    pub commit: String,
    pub grants: Vec<String>,
    /// Its code is there and nothing of it runs: `TEHAS_PLUGINS_OFF` names
    /// it, which only a move of the factory writes.
    #[serde(skip)]
    pub off: bool,
}

/// One plugin of a `tehas plugin --json`.
struct PluginRow {
    state: String,
    row: serde_json::Value,
}

/// The rows of such an answer, but the adapter's and those of plugins that
/// came in an annex: neither is an entry of the settings.
fn plugin_rows(json: &str) -> Result<Vec<PluginRow>, Error> {
    let PluginAnswer { api: _v1, plugins } = serde_json::from_str(json)?;
    let word = |p: &serde_json::Value, field: &str| {
        p.get(field)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    Ok(plugins
        .into_iter()
        .filter(|p| word(p, "kind") != "adapter" && word(p, "annex").is_empty())
        .map(|row| PluginRow {
            state: word(&row, "state"),
            row,
        })
        .collect())
}

impl RunningPlugin {
    /// Those of the answer `json`, in its order. One that is refused or not
    /// built yet is in force nowhere. A row in force that lacks a field kept
    /// here makes the whole answer one that does not read.
    pub fn parse(json: &str) -> Result<Vec<RunningPlugin>, Error> {
        plugin_rows(json)?
            .into_iter()
            .filter(|p| ["ready", "off"].contains(&p.state.as_str()))
            .map(|PluginRow { state, row }| {
                let p = RunningPlugin {
                    off: state == "off",
                    ..serde_json::from_value(row)?
                };
                // A person is shown these, and a commit is written back.
                let shown = |w: &String| w.bytes().all(|b| b.is_ascii_graphic());
                if !lower_hex(&p.commit, 40) || !p.grants.iter().all(shown) {
                    return Err(does_not_read("a plugin's commit or a grant of it"));
                }
                Ok(p)
            })
            .collect()
    }
}

/// How a plugin stands on a factory after an update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginStand {
    pub name: String,
    /// Why it is not ready, as the factory says it, in one line; None: it is.
    pub why: Option<String>,
}

impl PluginStand {
    /// Every plugin of the answer `json`, the adapter aside.
    pub fn parse(json: &str) -> Result<Vec<PluginStand>, Error> {
        #[derive(Deserialize)]
        struct Row {
            name: String,
            #[serde(default)]
            refusal: Option<String>,
        }
        plugin_rows(json)?
            .into_iter()
            .map(|PluginRow { state, row }| {
                let Row { name, refusal } = serde_json::from_value(row)?;
                let why = match (state.as_str(), refusal) {
                    ("ready", _) => None,
                    (_, Some(why)) => Some(why.replace(char::is_control, " ")),
                    _ => Some(format!("it is {state:?}")),
                };
                Ok(PluginStand { name, why })
            })
            .collect()
    }
}

/// The plugin skills one turn's system message holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shaping {
    /// One section per plugin, each after a blank line, headed with its
    /// label, its name and its pin. Empty with no skills.
    pub section: String,
    /// `<plugin>@<commit>:<id>` of each skill in it, in order.
    pub skills: Vec<String>,
    /// The label of each plugin in it, once, in order: what "Shaped with"
    /// names.
    pub labels: Vec<String>,
}

/// The arguments after `tehas` for `tehas refresh --pr <n> --json`: ask the
/// factory to refresh pull request `n` (host/docs/api.md, "tehas refresh").
/// `tehasbot refresh`, its 1.x alias, is not used. None for 0 or a number
/// past [`ISSUE_MAX`].
pub fn refresh_pr_args(pr: u64) -> Option<Vec<String>> {
    (1..=ISSUE_MAX).contains(&pr).then(|| {
        vec![
            "refresh".to_owned(),
            "--pr".to_owned(),
            pr.to_string(),
            "--json".to_owned(),
        ]
    })
}

/// The arguments after `tehas` for `tehas start <issue> --json`: approve
/// issue `issue` from the host, for the factory's next poll to start under
/// every hold (host/docs/api.md, "tehas start"). None for 0 or a number past
/// [`ISSUE_MAX`].
pub fn start_args(issue: u64) -> Option<Vec<String>> {
    (1..=ISSUE_MAX)
        .contains(&issue)
        .then(|| vec!["start".to_owned(), issue.to_string(), "--json".to_owned()])
}

/// The arguments after `tehas` for `tehas status --repo <settings> --state
/// <state>`: ask the loop of a settings tree how its parts stand on the
/// state folder it keeps. The upgrade check runs it on the signed release
/// it brought along, and adds `--json` for the program's reading.
pub fn status_args(repo: &str, state: &str) -> Vec<String> {
    vec![
        "status".to_owned(),
        "--repo".to_owned(),
        repo.to_owned(),
        "--state".to_owned(),
        state.to_owned(),
    ]
}

/// What `tehas start <issue> --json` printed.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Start {
    pub(crate) api: V1,
    pub(crate) issue: u64,
    /// What was recorded, or taken back by `--clear`; None from a `--clear`
    /// that found none.
    #[serde(default)]
    pub(crate) approval: Option<HostApproval>,
    #[serde(default)]
    pub(crate) cleared: bool,
}

/// The approval `tehas start` recorded: `by` and `how` are both `host`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct HostApproval {
    pub(crate) at: DateTime<Utc>,
    pub(crate) by: String,
    pub(crate) how: String,
}

impl Start {
    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }

    /// The answer records a host approval of `issue` and takes none back.
    pub fn approved(&self, issue: u64) -> bool {
        self.issue == issue
            && !self.cleared
            && self
                .approval
                .as_ref()
                .is_some_and(|a| a.by == "host" && a.how == "host")
    }
}

/// What `tehas start <issue>` said, from its exit status and what a backend
/// keeps of its standard error ([`factory::Output::stderr`]). An exit it does
/// not know is [`StartAsk::Broken`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StartAsk {
    /// 0: the approval was recorded. The next poll starts the issue when
    /// there is room and nothing holds it.
    Approved,
    /// 1: GitHub has no open issue of that number or did not answer, or the
    /// state store refused. Nothing was recorded. Holds tehas's reason.
    Refused(String),
    /// 64, 78 or any other: a bad argument or settings that do not read.
    /// Nothing was recorded, and asking again changes nothing.
    Broken(i32),
}

impl StartAsk {
    pub fn from_exit(code: i32, stderr: &str) -> StartAsk {
        match code {
            0 => StartAsk::Approved,
            1 => StartAsk::Refused(stderr.trim().to_owned()),
            other => StartAsk::Broken(other),
        }
    }

    /// What `tehas start <issue> --json` said, from what the command gave
    /// back, a command that did not run included: nothing is a start until
    /// the exit approves, the answer reads, and it records the host's
    /// approval of `issue` ([`Start::approved`]); every other case is the
    /// words that say why nothing was recorded, naming the command
    /// `tehas start <issue>`. For a caller that ran the start through the
    /// handle's raw [`factory::Factory::start`] and holds only the output:
    /// industry's millwright, which starts work this way alone. Its
    /// siblings: [`StartAsk::from_exit`] reads the exit and the words of a
    /// refusal, [`Start::approved`] the answer.
    pub fn recorded(issue: u64, answer: std::io::Result<factory::Output>) -> Result<(), String> {
        let out = answer.map_err(|e| format!("tehas start {issue}: {e}"))?;
        let code = out.status.unwrap_or(-1);
        match StartAsk::from_exit(code, &out.stderr) {
            StartAsk::Approved => {}
            StartAsk::Refused(why) => {
                let why = bounded::quoted(&why);
                return Err(format!("tehas start {issue}: refused: it said {why}"));
            }
            // Broken, or an answer industry does not know: nothing it can
            // count on was recorded.
            _ => {
                return Err(format!("tehas start {issue}: {}", out.failure()));
            }
        }
        let text = std::str::from_utf8(&out.stdout)
            .map_err(|_| format!("tehas start {issue}: its answer is not UTF-8"))?;
        let answer = Start::parse(text.trim()).map_err(|e| format!("tehas start {issue}: {e}"))?;
        if !answer.approved(issue) {
            return Err(format!(
                "tehas start {issue}: its answer records no host approval of #{issue}"
            ));
        }
        Ok(())
    }
}

/// What `tehas refresh --pr N --json` printed (api/refresh.schema.json), on
/// exit 0, 3 and 1. Only what industry reads is kept.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Refresh {
    pub(crate) api: V1,
    /// The request was written.
    pub(crate) asked: bool,
    /// Why it was not, for a person.
    #[serde(default)]
    pub(crate) why: Option<String>,
}

impl Refresh {
    pub(crate) fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }
}

/// What `tehas refresh --pr N --json` said, from its exit status, the object
/// on its standard output and what a backend keeps of its standard error
/// ([`factory::Output::stderr`]). An exit it does not know, or an object that
/// says the other way, is [`RefreshAsk::Broken`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RefreshAsk {
    /// 0: the request was written. The dispatcher checks it again at the
    /// start.
    Written,
    /// 3: not a pull request the factory refreshes, or it does not conflict.
    /// Nothing was written. Holds why, as tehas said it.
    Declined(String),
    /// 1: a call to GitHub failed or its answer could not be read. Nothing
    /// was written or removed, so asking again is safe.
    Retry,
    /// 64, 78 or any other: an argument it does not know, or its settings
    /// are missing or malformed. Asking again changes nothing.
    Broken(i32),
}

/// What tehas puts before the reason of a decline on standard error.
const DECLINED: &str = "is not refreshed: ";

/// The most characters of a decline's reason kept. The same as the cut
/// provision gives standard error, so the loop's records and `industry
/// status` hold one line of the same size whichever source gave it.
pub(crate) const DECLINE_MAX: usize = 200;

/// The first line of `text` that is not blank, trimmed and cut to
/// [`DECLINE_MAX`] characters.
fn decline_line(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    line.trim().chars().take(DECLINE_MAX).collect()
}

impl RefreshAsk {
    /// The exit status decides; the object, when it reads, gives the reason
    /// of a decline. Without one the reason is read from standard error.
    /// Either way the reason is one line of at most [`DECLINE_MAX`]
    /// characters.
    pub fn from_exit(code: i32, stdout: &str, stderr: &str) -> RefreshAsk {
        let said = Refresh::parse(stdout).ok();
        if let (Some(r), 0 | 3) = (&said, code)
            && r.asked != (code == 0)
        {
            return RefreshAsk::Broken(code);
        }
        match code {
            0 => RefreshAsk::Written,
            3 => {
                let why = said
                    .and_then(|r| r.why)
                    .map(|why| decline_line(&why))
                    .filter(|why| !why.is_empty())
                    .unwrap_or_else(|| {
                        decline_line(stderr.split_once(DECLINED).map_or(stderr, |(_, why)| why))
                    });
                RefreshAsk::Declined(why)
            }
            1 => RefreshAsk::Retry,
            other => RefreshAsk::Broken(other),
        }
    }

    /// What `tehas refresh --pr <pr> --json` said, from its exit status and
    /// the bytes it printed: the same read as [`RefreshAsk::from_exit`],
    /// for a caller that holds only the bytes and never decodes them
    /// itself.
    pub fn read(code: i32, stdout: &[u8], stderr: &str) -> RefreshAsk {
        Self::from_exit(code, &String::from_utf8_lossy(stdout), stderr)
    }
}

/// `tehas history --json`: what has ended, oldest first. tehas names the
/// list `runs`, since it holds planning turns too.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct History {
    pub(crate) api: V1,
    /// tehas leaves out a line of its store it cannot read. A line it
    /// prints that does not read here makes the history unreadable, so a
    /// reader holding a cursor never moves it past a line it did not see.
    #[serde(rename = "runs", deserialize_with = "readable_items")]
    pub cycles: Vec<Cycle>,
    #[serde(default)]
    pub next: Option<String>,
}

impl History {
    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }

    /// What `tehas history --json` printed, read from the bytes it gave,
    /// `shown` naming the command in the reason: for a caller that runs the
    /// read itself and holds only the bytes. Its sibling on the handle,
    /// [`factory::Factory::history_read`], runs the command as well.
    pub fn read(shown: &str, stdout: &[u8]) -> Result<History, String> {
        read_answer(shown, stdout, History::parse)
    }
}

/// The arguments after `tehas` for `tehas history --json`: every line,
/// for a reader that holds no cursor yet.
pub fn history_all() -> Vec<String> {
    ["history", "--json"].map(str::to_owned).to_vec()
}

/// The cap of a cycle the factory stopped for its disk: its scratch over
/// `TEHAS_SCRATCH_MAX`, or the scratch's disk under `TEHAS_CYCLE_STOP_FREE`
/// (tehas host/docs/tools.md). `tehas history` gives it as `cap`.
pub const CAP_DISK: &str = "disk";

/// `tehas history --json` with each line kept as tehas printed it, for a
/// reader that stores or passes on the lines rather than reading them.
/// The list is `runs`, as in [`History`]: tehas always gives it, so left
/// out, null or not a list, the answer does not read.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct HistoryLines {
    pub(crate) api: V1,
    #[serde(rename = "runs", deserialize_with = "readable_items")]
    pub cycles: Vec<Value>,
    #[serde(default)]
    pub next: Option<String>,
}

impl HistoryLines {
    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }

    /// What `tehas history --json` printed, each line kept as tehas
    /// printed it, read from the bytes it gave, `shown` naming the
    /// command in the reason: for a caller that runs the read itself and
    /// holds only the bytes.
    pub fn read(shown: &str, stdout: &[u8]) -> Result<Self, String> {
        read_answer(shown, stdout, HistoryLines::parse)
    }

    /// The cursor of each line that has one, in the order of the lines.
    pub fn cursors(&self) -> impl Iterator<Item = &str> {
        self.cycles
            .iter()
            .filter_map(|line| line.get("cursor")?.as_str())
    }
}

/// `tehas export --json --after <cursor> <dir>`: what the archive keeps of
/// it, the cursor to keep, which is the last run copied or the cursor given
/// to `--after` when none was. The runs it copied are read from the
/// directory, not from here.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Export {
    pub(crate) api: V1,
    pub next: String,
}

impl Export {
    pub(crate) fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }

    /// What `tehas export --json` printed, read from the bytes it gave,
    /// `shown` naming the command in the reason.
    pub fn read(shown: &str, stdout: &[u8]) -> Result<Self, String> {
        read_answer(shown, stdout, Export::parse)
    }
}

/// When a line of [`HistoryLines`] ended: none when it leaves `ended` out
/// or it does not read as a time.
pub fn line_ended(line: &Value) -> Option<DateTime<Utc>> {
    #[derive(Deserialize)]
    struct Ended {
        #[serde(default, deserialize_with = "readable")]
        ended: Option<DateTime<Utc>>,
    }
    serde_json::from_value::<Ended>(line.clone()).ok()?.ended
}

/// Whether `json` is an object that says `"api": 1`, whatever else it holds:
/// an answer in this version whose other fields may still not read.
pub fn speaks_v1(json: &str) -> bool {
    #[derive(Deserialize)]
    struct Speaks {
        #[allow(dead_code)]
        api: V1,
    }
    serde_json::from_str::<Speaks>(json).is_ok()
}

/// How a cycle started, history's and status's `how`, in tehas 2.0's
/// words. A word industry does not know, 1.x's among them, is
/// [`How::Unknown`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum How {
    Approved,
    Refresh,
    OutageRetry,
    Millwright,
    Host,
    Reply,
    Answer,
    Hand,
    /// A word tehas gives that industry does not know.
    #[serde(other)]
    Unknown,
}

/// What a line of `tehas history` is: a cycle or a planning turn. A kind
/// industry does not know is [`CycleKind::Unknown`]: the line is kept, and a
/// reader that counts cycles or turns passes over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum CycleKind {
    Work,
    Plan,
    /// A kind tehas names that industry does not know.
    #[serde(other)]
    Unknown,
}

/// One line of `tehas history --json`, with the fields the ticket page
/// reads. Each is none when the line leaves it out or it does not read,
/// save `outcome` and `step`: millwright's refused-read decides by them,
/// so one that is there and does not read fails the line.
/// Where the step was comes under `progress` ([`hoist_progress`]).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase")]
pub struct Cycle {
    /// The line's place in history: the seconds of its end, the issue, and
    /// the number the store gave the line as it wrote it, one number across
    /// cycles and planning turns (`1760700000-12-41`). Pass it as `--after`
    /// to read what was written since.
    #[serde(default, deserialize_with = "readable")]
    pub cursor: Option<String>,
    pub kind: CycleKind,
    pub issue: u64,
    #[serde(default, deserialize_with = "readable")]
    pub started: Option<DateTime<Utc>>,
    #[serde(default, deserialize_with = "readable")]
    pub ended: Option<DateTime<Utc>>,
    /// The exit status of the cycle's unit.
    #[serde(default, deserialize_with = "readable")]
    pub status: Option<i64>,
    #[serde(default, deserialize_with = "readable_needed")]
    pub outcome: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub pr: Option<String>,
    /// The step a cycle ended in, and where it was.
    #[serde(default, deserialize_with = "readable_needed")]
    pub step: Option<String>,
    #[serde(default, deserialize_with = "count")]
    pub step_number: Option<u32>,
    #[serde(default, deserialize_with = "count")]
    pub step_total: Option<u32>,
    #[serde(default, deserialize_with = "count")]
    pub round: Option<u32>,
    /// A planning turn's number in its session.
    #[serde(default, deserialize_with = "count")]
    pub turn: Option<u32>,
    /// The cap a cycle stopped at, as a word.
    #[serde(default, deserialize_with = "readable")]
    pub cap: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub parked: Option<bool>,
    /// Why a parked cycle waits, as a word: `merge` for a person to merge.
    #[serde(default, deserialize_with = "readable")]
    pub park_reason: Option<String>,
    /// What kind of failure ended the cycle, as a word; none when it did not
    /// fail.
    #[serde(default, deserialize_with = "readable")]
    pub failure_kind: Option<String>,
    /// The cause of the failure, as a word.
    #[serde(default, deserialize_with = "readable")]
    pub failure_cause: Option<String>,
    /// How the cycle started.
    #[serde(default, deserialize_with = "readable")]
    pub how: Option<How>,
    /// Whether the cycle's provider was asked.
    #[serde(default, deserialize_with = "readable")]
    pub provider: Option<bool>,
    /// On the park of a run of parks only: the parks in a row before it that
    /// stopped exactly as this one did, so 1 on the first repeat.
    #[serde(default, deserialize_with = "count")]
    pub repeat: Option<u32>,
    /// The cycle's id, `<issue>-<attempt>`, on a work line: the one a
    /// running cycle has in `tehas status` (feature `cycle-ids`).
    #[serde(default, deserialize_with = "readable")]
    pub cycle: Option<String>,
    /// The end word tehas decided for a work line, from its closed set
    /// (`offered`, `merged`, `handoff`, `parked`, `failed`, `refused`,
    /// `stopped`).
    #[serde(default, deserialize_with = "readable")]
    pub end: Option<String>,
    /// The number of the change the line names, whose address is `pr`.
    #[serde(default, deserialize_with = "number")]
    pub change: Option<u64>,
    /// When a line was written after its end: a lost cycle's, whose `ended`
    /// is when it was last heard from.
    #[serde(default, deserialize_with = "readable")]
    pub recorded: Option<DateTime<Utc>>,
    /// True when a signal stopped the cycle; left out otherwise.
    #[serde(default, deserialize_with = "readable")]
    pub signalled: Option<bool>,
    /// Who asked for the cycle or the turn; none for one run by hand.
    #[serde(default, deserialize_with = "readable")]
    pub by: Option<String>,
}

impl<'de> Deserialize<'de> for Cycle {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = hoist_progress(Value::deserialize(d)?, &CYCLE_PROGRESS);
        Cycle::deserialize(v).map_err(serde::de::Error::custom)
    }
}

/// The arguments after `tehas` for `tehas disk --cycles --json`. Never
/// `--publish`, the one form of `tehas disk` that writes.
pub fn disk_cycles_args() -> Vec<String> {
    ["disk", "--cycles", "--json"].map(str::to_owned).to_vec()
}

/// How tehas names a cycle's container: `tehas-work-<issue>`.
const CYCLE_CONTAINER: &str = "tehas-work-";

/// What one running cycle writes, from `tehas disk --cycles --json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CycleWrites {
    pub issue: u64,
    /// `tehas-work-<issue>`, checked against the issue.
    pub container: String,
    /// Its writable layer, or None when tehas could not read it.
    pub writable_bytes: Option<u64>,
    /// What its block device has written, or None when tehas could not read
    /// it.
    pub block_written_bytes: Option<u64>,
    /// Why a figure is None. Every None figure has one.
    pub why: Option<String>,
}

/// The `cycles` of `tehas disk --cycles --json`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Cycles {
    /// The daemon answered: one entry per running cycle, none when no cycle
    /// runs.
    Read(Vec<CycleWrites>),
    /// The daemon would not list the containers. Nothing is known of who
    /// writes, which is not the same as nobody writing.
    Unreadable { why: String },
    /// A state industry does not know, as tehas wrote it. Nothing is known
    /// of who writes, as with [`Cycles::Unreadable`]; whatever else the
    /// answer holds is not read.
    Unknown { state: String },
}

/// `tehas disk --cycles --json`, the part industry reads (host/docs/api.md,
/// "tehas disk"). Stricter than the rest of this crate: a state it does not
/// know reads as nothing known, every container must be the one of its
/// issue, and a figure that is none must say why, so a reading that is not
/// whole is never read as a cycle that wrote nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskCycles {
    pub cycles: Cycles,
}

#[derive(Deserialize)]
struct RawDisk {
    #[allow(dead_code)]
    api: V1,
    #[serde(default)]
    cycles: Option<RawCycles>,
}

#[derive(Deserialize)]
struct RawCycles {
    state: String,
    #[serde(default)]
    why: Option<String>,
    #[serde(default)]
    list: Option<Vec<RawCycle>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCycle {
    issue: u64,
    container: String,
    #[serde(default)]
    writable_bytes: Option<u64>,
    #[serde(default)]
    block_written_bytes: Option<u64>,
    #[serde(default)]
    why: Option<String>,
}

impl DiskCycles {
    /// What `tehas disk --cycles --json` printed, read from the bytes it
    /// gave, `shown` naming the command in the reason: for a caller that
    /// runs the read itself and holds only the bytes.
    pub fn read(shown: &str, stdout: &[u8]) -> Result<DiskCycles, String> {
        read_answer(shown, stdout, DiskCycles::parse)
    }

    pub fn parse(json: &str) -> Result<Self, Error> {
        let raw: RawDisk = serde_json::from_str(json)?;
        let refuse = |why: String| Error::Json(serde::de::Error::custom(why));
        let cycles = raw
            .cycles
            .ok_or_else(|| refuse("the answer has no cycles".to_owned()))?;
        let why = cycles.why.filter(|w| !w.trim().is_empty());
        match (cycles.state.as_str(), cycles.list) {
            ("unreadable", None) => {
                let why = why.ok_or_else(|| refuse("unreadable cycles say no why".to_owned()))?;
                Ok(DiskCycles {
                    cycles: Cycles::Unreadable { why },
                })
            }
            ("unreadable", Some(_)) => Err(refuse("unreadable cycles carry a list".to_owned())),
            ("read", None) => Err(refuse("cycles read carry no list".to_owned())),
            ("read", Some(list)) => {
                let mut out: Vec<CycleWrites> = Vec::with_capacity(list.len());
                for c in list {
                    if !(1..=ISSUE_MAX).contains(&c.issue) {
                        return Err(refuse(format!("cycle of #{}: no issue", c.issue)));
                    }
                    if c.container != format!("{CYCLE_CONTAINER}{}", c.issue) {
                        return Err(refuse(format!(
                            "cycle of #{}: its container is {:?}",
                            c.issue, c.container
                        )));
                    }
                    if out.iter().any(|o| o.issue == c.issue) {
                        return Err(refuse(format!("cycle of #{} is listed twice", c.issue)));
                    }
                    let why = c.why.filter(|w| !w.trim().is_empty());
                    let unknown = c.writable_bytes.is_none() || c.block_written_bytes.is_none();
                    if unknown && why.is_none() {
                        return Err(refuse(format!(
                            "cycle of #{}: a figure is null and says no why",
                            c.issue
                        )));
                    }
                    out.push(CycleWrites {
                        issue: c.issue,
                        container: c.container,
                        writable_bytes: c.writable_bytes,
                        block_written_bytes: c.block_written_bytes,
                        why,
                    });
                }
                Ok(DiskCycles {
                    cycles: Cycles::Read(out),
                })
            }
            (state, _) if state.trim().is_empty() => {
                Err(refuse("the cycles name no state".to_owned()))
            }
            (state, _) => Ok(DiskCycles {
                cycles: Cycles::Unknown {
                    state: state.to_owned(),
                },
            }),
        }
    }
}

/// tehas's rule for the id of a host message: 1 to 32 of `a-z`, `0-9` and
/// `-`.
fn id_ok(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The most messages `tehas host-message` keeps; a 21st `set` is refused.
pub const HOST_MESSAGES_MAX: usize = 20;

/// The longest text of a host message, in characters.
pub const HOST_MESSAGE_TEXT_MAX: usize = 200;

/// How loud a host message is. `warn` and `alert` make the factory's health
/// `warn`; `info` changes no status.
/// A level industry does not know, in a message another host or a newer
/// tehas set, is [`HostMessageLevel::Unknown`]; it is never sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum HostMessageLevel {
    Info,
    Warn,
    Alert,
    /// A level tehas names that industry does not know.
    #[serde(other)]
    Unknown,
}

impl HostMessageLevel {
    /// The level as `--level` takes it. None for a level industry does not
    /// know, which it has no word to send for.
    pub(crate) fn word(self) -> Option<&'static str> {
        match self {
            HostMessageLevel::Info => Some("info"),
            HostMessageLevel::Warn => Some("warn"),
            HostMessageLevel::Alert => Some("alert"),
            HostMessageLevel::Unknown => None,
        }
    }
}

/// One message of `tehas host-message list --json`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct HostMessage {
    pub id: String,
    pub(crate) level: HostMessageLevel,
    pub(crate) text: String,
    #[serde(default)]
    pub(crate) link: Option<String>,
    /// When it was last set, UTC.
    pub(crate) at: DateTime<Utc>,
}

/// `tehas host-message list --json`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct HostMessages {
    pub(crate) api: V1,
    pub messages: Vec<HostMessage>,
}

impl HostMessages {
    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }
}

/// The arguments after `tehas` for `tehas host-message list --json`.
pub(crate) fn host_message_list() -> Vec<String> {
    [HOST_MESSAGE, "list", "--json"].map(str::to_owned).to_vec()
}

/// `tehas host-message clear <id>`. None when `id` is not one tehas accepts.
pub(crate) fn host_message_clear(id: &str) -> Option<Vec<String>> {
    id_ok(id).then(|| [HOST_MESSAGE, "clear", id].map(str::to_owned).to_vec())
}

/// The characters tehas turns into spaces in a host message's text.
fn host_text_replaced(c: char) -> bool {
    matches!(c, '\u{1}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{2028}' | '\u{2029}')
}

/// `text` as `tehas host-message set` keeps it: control characters and line
/// separators become spaces and the spaces around it go. None when what is
/// left is empty or longer than [`HOST_MESSAGE_TEXT_MAX`] characters.
pub fn host_message_text(text: &str) -> Option<String> {
    let folded: String = text
        .chars()
        .map(|c| if host_text_replaced(c) { ' ' } else { c })
        .collect();
    let kept = folded.trim_matches(' ');
    (1..=HOST_MESSAGE_TEXT_MAX)
        .contains(&kept.chars().count())
        .then(|| kept.to_owned())
}

/// tehas's rules for a host message's link (`url_host` in its
/// console/src/panel.rs): at most 512 printable ASCII characters, `https://`
/// or `http://`, no user or password, a numeric port if any, and a host
/// name or a bracketed address.
pub fn host_message_link_ok(url: &str) -> bool {
    if url.len() > 512 || !url.bytes().all(|b| b.is_ascii_graphic()) {
        return false;
    }
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.contains(']') => (h, Some(p)),
        _ => (authority, None),
    };
    if port.is_some_and(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    let named = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && host.split('.').any(|l| !l.is_empty());
    let literal = host.len() > 2
        && host.starts_with('[')
        && host.ends_with(']')
        && host[1..host.len() - 1]
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.');
    named || literal
}

/// `tehas host-message set`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostMessageSet {
    pub id: String,
    pub level: HostMessageLevel,
    /// As tehas keeps it ([`host_message_text`]), so what is sent is what
    /// a later list shows.
    pub text: String,
    pub link: Option<String>,
}

impl HostMessageSet {
    /// The arguments after `tehas`. None when tehas would refuse a field or
    /// change the text, or the level is one industry does not know.
    /// Internal since 2.0: a caller sets a message through
    /// `factory::Factory::host_message_set`.
    pub(crate) fn args(&self) -> Option<Vec<String>> {
        let level = self.level.word()?;
        let ok = id_ok(&self.id)
            && host_message_text(&self.text).as_deref() == Some(self.text.as_str())
            && self.link.as_deref().is_none_or(host_message_link_ok);
        if !ok {
            return None;
        }
        let mut args = [
            HOST_MESSAGE,
            "set",
            &self.id,
            "--level",
            level,
            "--text",
            &self.text,
        ]
        .map(str::to_owned)
        .to_vec();
        if let Some(link) = &self.link {
            args.push("--link".to_owned());
            args.push(link.clone());
        }
        Some(args)
    }

    /// Whether `shown` already says this, so setting it again would only
    /// move its time.
    pub fn shown_by(&self, shown: &HostMessage) -> bool {
        shown.id == self.id
            && shown.level == self.level
            && shown.text == self.text
            && shown.link == self.link
    }
}
