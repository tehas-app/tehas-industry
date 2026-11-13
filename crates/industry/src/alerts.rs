//! The alerts (tehas-industry#470): what only industry sees of a factory,
//! across its time and its queue. A factory that takes no new work for longer
//! than `pause_after` is `paused`; one where work waits and nothing has moved
//! for `freeze_after` is `frozen`; one that a single ticket holds is
//! `held-by-one`. A part the liveness check finds failing is `liveness`, on
//! each factory it affects ([`crate::liveness::factory_alerts`]).
//!
//! The loop reads each factory's status every turn and hands it to
//! [`observe`], which is pure: the clock comes in, and what to keep comes back
//! as the factory's [`Watch`]. An alert ends on its own when its condition
//! clears; [`changes`] says which alerts started and ended between two turns,
//! for the loop's journal. [`write_all`] sends each answering factory its
//! alerts: as host messages (`tehas host-message`, tehas v0.29.0) to a
//! factory that lists `host-message` and `host-message-health`, which shows
//! them in its health, status, MCP and dashboard with the workshop down.
//! An older factory is written them as `state/industry/alerts.json`, an
//! empty list when there are none, so it can tell "no alerts" from "no
//! industry". That file goes when `factory_api::LOWEST` reaches v0.29.0
//! (#812).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::io;

use chrono::{DateTime, SecondsFormat};
use decision::Seconds;
use factory_api::{
    HostMessageLevel, HostMessageSet, HostMessages, Status, host_message_clear,
    host_message_link_ok, host_message_list,
};
use futures_util::future::join_all;
use queue::ticket::label::PAUSE;
use serde::{Deserialize, Serialize};
pub use wire::alerts::{Alert, Kind};

use crate::backend::{Backend, Output};
use crate::tick::Memory;

/// A ticket that starts this many times within [`RESTART_WINDOW`] holds the
/// factory: its cycles park or fail and it takes the lane again.
pub const RESTARTS: usize = 3;
/// The window [`RESTARTS`] are counted in: six hours.
pub const RESTART_WINDOW: Seconds = 6 * 3600;
/// Where the alerts are written, under the factory's tehas home, for a
/// factory older than host messages.
pub const FILE: &str = "state/industry/alerts.json";
/// What every host message industry sets begins its id with. Industry
/// clears only these, so a message an operator set stays.
pub const MESSAGE_PREFIX: &str = "industry-";

/// The cycle that alone fills the factory's slice, and since when.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alone {
    pub issue: u64,
    /// When its cycle started, which tells one cycle of the issue from the
    /// next.
    pub cycle: Seconds,
    pub since: Seconds,
}

/// What one factory's alerts are decided from, kept across turns and
/// restarts of the loop. Every field defaults, so a saved file of an older
/// loop still loads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Watch {
    /// A status has been read since industry began watching. Until then no
    /// cycle can have been seen to start or end.
    pub seen: bool,
    /// Since when the factory takes no new work.
    pub stopped_since: Option<Seconds>,
    /// The cycles running at the last read: the issue and when it started.
    pub cycles: BTreeSet<(u64, Seconds)>,
    /// When a cycle was last seen to start or end, or when watching began.
    pub moved_at: Option<Seconds>,
    /// What moved then, for a person; none when nothing has been seen to.
    pub moved: Option<String>,
    /// The issues waiting at the last read that could read them.
    pub waiting: Option<u32>,
    /// Since when work has waited without a break.
    pub waiting_since: Option<Seconds>,
    /// When each issue's cycles started, within the last [`RESTART_WINDOW`].
    pub starts: BTreeMap<u64, Vec<Seconds>>,
    /// The cycle that alone fills the slice while work waits.
    pub alone: Option<Alone>,
    /// The alerts that hold, newest first.
    pub alerts: Vec<Alert>,
}

/// Where an alert points: the factory's repository, for an issue, and its
/// dashboard's domain, for the factory.
#[derive(Clone, Copy, Debug)]
pub struct Links<'a> {
    pub repo: &'a str,
    pub domain: Option<&'a str>,
}

impl Links<'_> {
    /// The factory's page: its dashboard, or its repository without one.
    /// Always a full https address: tehas shows a link only when it is one.
    pub fn page(&self) -> String {
        match self.domain {
            Some(d) => format!("https://{d}/"),
            None => format!("https://github.com/{}", self.repo),
        }
    }

    pub fn issue(&self, issue: u64) -> String {
        format!("https://github.com/{}/issues/{issue}", self.repo)
    }
}

/// Why a factory takes no new work, as it says it, and how to end it. None
/// when it takes work.
///
/// Paused is either pause switch. Drained is a limit of 0 cycles that lasts
/// until cleared, which is what `tehas drain` sets; a limit that expires is
/// industry's own, set every turn, and holding a factory for priority or a
/// budget is not a pause.
fn stopped(status: &Status, name: &str) -> Option<(String, String)> {
    // The factory's own words for its hold, when they are about this.
    let said = |why: &str| {
        status
            .hold
            .as_ref()
            .filter(|h| h.why == why)
            .map(|h| h.text.clone())
    };
    let p = status.paused;
    if p.local || p.label {
        let reason = said("pause").unwrap_or_else(|| match (p.local, p.label) {
            (true, false) => "paused by tehas pause on the factory".to_owned(),
            (false, true) => format!("paused by {PAUSE} on the control issue"),
            _ => format!("paused by tehas pause and by {PAUSE} on the control issue"),
        });
        let end = match (p.local, p.label) {
            (true, false) => "tehas resume on the factory".to_owned(),
            (false, true) => format!("take {PAUSE} off the control issue"),
            _ => format!("tehas resume on the factory, and take {PAUSE} off the control issue"),
        };
        return Some((reason, end));
    }
    if status.limit.lasts() && status.limit.cycles == Some(0) {
        let reason =
            said("limit").unwrap_or_else(|| "draining: a limit of 0 cycles until cleared".into());
        return Some((reason, format!("industry factory undrain {name}")));
    }
    None
}

fn plural(n: u32, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The factory's watch after a read of its `status` at `now`, with the
/// alerts that hold. `pause_after` and `freeze_after` are the factory's
/// `[alerts]`; `None` is off. `held-by-one` is a kind of freeze, so
/// `freeze_after` off turns it off too.
///
/// - `paused`: no new work (paused, or drained) since longer than
///   `pause_after`.
/// - `frozen`: issues wait, the factory is not paused, and no cycle has
///   started or ended for `freeze_after` while they waited.
/// - `held-by-one`: an issue started [`RESTARTS`] times in
///   [`RESTART_WINDOW`], or its cycle alone has filled the slice for
///   `freeze_after` while others wait. While one ticket holds the factory it
///   is said as that and not as `frozen` too.
///
/// An alert that held before keeps its `since`.
pub fn observe(
    prev: &Watch,
    status: &Status,
    name: &str,
    set: &settings::Alerts,
    links: &Links,
    now: Seconds,
) -> Watch {
    let mut w = prev.clone();

    let cycles: BTreeSet<(u64, Seconds)> = status
        .running
        .iter()
        .map(|r| (r.issue, r.since.timestamp()))
        .collect();
    if prev.seen {
        let started: Vec<&(u64, Seconds)> = cycles.difference(&prev.cycles).collect();
        let ended: Vec<&(u64, Seconds)> = prev.cycles.difference(&cycles).collect();
        let moved = match (started.last(), ended.last()) {
            (Some((issue, _)), _) => Some(format!("the cycle of #{issue} started")),
            (None, Some((issue, _))) => Some(format!("the cycle of #{issue} ended")),
            (None, None) => None,
        };
        if moved.is_some() {
            w.moved_at = Some(now);
            w.moved = moved;
        }
        for (issue, since) in started {
            w.starts.entry(*issue).or_default().push(*since);
        }
    } else {
        w.moved_at = Some(now);
        w.moved = None;
    }
    w.seen = true;
    w.cycles = cycles;
    for starts in w.starts.values_mut() {
        starts.retain(|at| now - at < RESTART_WINDOW);
    }
    w.starts.retain(|_, s| !s.is_empty());

    let stop = stopped(status, name);
    w.stopped_since = stop.as_ref().map(|_| prev.stopped_since.unwrap_or(now));

    // A poll that could not read the queue says nothing about it: the last
    // count that read stands.
    if let Some(d) = &status.demand {
        w.waiting = Some(d.waiting);
    }
    let waiting = w.waiting.unwrap_or(0);
    // The wait that counts toward `frozen` is one while the factory takes
    // work: a factory just undrained has not frozen for the hours it was
    // drained, which `paused` said.
    w.waiting_since = (waiting > 0 && stop.is_none()).then(|| prev.waiting_since.unwrap_or(now));

    w.alone = match (
        status.hold.as_ref().map(|h| h.why.as_str()),
        status.running.as_slice(),
    ) {
        (Some("slice"), [one]) if waiting > 0 => {
            let cycle = one.since.timestamp();
            let since = match prev.alone {
                Some(a) if a.issue == one.issue && a.cycle == cycle => a.since,
                _ => now,
            };
            Some(Alone {
                issue: one.issue,
                cycle,
                since,
            })
        }
        _ => None,
    };

    let mut alerts = Vec::new();
    if let (Some(after), Some(since), Some((reason, end))) =
        (set.pause_after, w.stopped_since, &stop)
        && now - since >= after
    {
        alerts.push(Alert {
            kind: Kind::Paused,
            since,
            text: format!("Takes no new work: {reason}. To end it: {end}."),
            link: links.page(),
        });
    }
    if let Some(after) = set.freeze_after {
        for (issue, starts) in &w.starts {
            if starts.len() >= RESTARTS {
                alerts.push(Alert {
                    kind: Kind::HeldByOne,
                    since: starts.iter().copied().min().unwrap_or(now),
                    text: format!(
                        "#{issue} started {} times in 6 hours: its cycles park or fail and it takes the lane again.",
                        starts.len()
                    ),
                    link: links.issue(*issue),
                });
            }
        }
        if let Some(a) = w.alone
            && now - a.since >= after
            && !alerts.iter().any(|x| x.link == links.issue(a.issue))
        {
            alerts.push(Alert {
                kind: Kind::HeldByOne,
                since: a.since,
                text: format!(
                    "#{}'s cycle alone fills the slice, and nothing else starts while {} {}.",
                    a.issue,
                    plural(waiting, "issue", "issues"),
                    if waiting == 1 { "waits" } else { "wait" },
                ),
                link: links.issue(a.issue),
            });
        }
        let held = alerts.iter().any(|a| a.kind == Kind::HeldByOne);
        if !held
            && stop.is_none()
            && let (Some(waited), Some(moved)) = (w.waiting_since, w.moved_at)
        {
            let since = waited.max(moved);
            if now - since >= after {
                let last = match &w.moved {
                    Some(m) => format!("the last thing that moved: {m}"),
                    None => "nothing has moved since industry began watching".to_owned(),
                };
                alerts.push(Alert {
                    kind: Kind::Frozen,
                    since,
                    text: format!(
                        "{} {} and no cycle has started or ended; {last}.",
                        plural(waiting, "issue", "issues"),
                        if waiting == 1 { "waits" } else { "wait" },
                    ),
                    link: links.page(),
                });
            }
        }
    }
    for a in &mut alerts {
        if let Some(old) = prev.alerts.iter().find(|o| o.key() == a.key()) {
            a.since = old.since;
        }
    }
    alerts.sort_by(|a, b| b.since.cmp(&a.since).then(a.kind.cmp(&b.kind)));
    w.alerts = alerts;
    w
}

/// An alert that started or ended between two turns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Started(Alert),
    Ended(Alert),
}

impl Change {
    /// The journal's line for it, about factory `name`.
    pub fn line(&self, name: &str) -> String {
        match self {
            Change::Started(a) => format!("{name}: alert {}: {}", a.kind.word(), a.text),
            Change::Ended(a) => format!(
                "{name}: alert {} ended; it held since {}",
                a.kind.word(),
                stamp(a.since)
            ),
        }
    }
}

/// What started and what ended from `prev` to `next`.
pub fn changes(prev: &[Alert], next: &[Alert]) -> Vec<Change> {
    let mut out = Vec::new();
    for a in next {
        if !prev.iter().any(|p| p.key() == a.key()) {
            out.push(Change::Started(a.clone()));
        }
    }
    for p in prev {
        if !next.iter().any(|a| a.key() == p.key()) {
            out.push(Change::Ended(p.clone()));
        }
    }
    out
}

/// A moment as the file says it: RFC 3339 in UTC, to the second, the way
/// tehas stamps its own `status --json`.
pub fn stamp(at: Seconds) -> String {
    DateTime::from_timestamp(at, 0)
        .map(|t| t.to_rfc3339_opts(SecondsFormat::Secs, true))
        .unwrap_or_default()
}

/// One alert as the file holds it.
#[derive(Serialize)]
struct FileAlert<'a> {
    kind: &'static str,
    since: String,
    text: &'a str,
    link: &'a str,
}

#[derive(Serialize)]
struct FileBody<'a> {
    time: String,
    alerts: Vec<FileAlert<'a>>,
}

/// `state/industry/alerts.json` for `alerts` at `now`:
/// `{ "time", "alerts": [{ "kind", "since", "text", "link" }] }`, with an
/// empty list when there are none.
pub fn file(alerts: &[Alert], now: Seconds) -> Vec<u8> {
    let body = FileBody {
        time: stamp(now),
        alerts: alerts
            .iter()
            .map(|a| FileAlert {
                kind: a.kind.word(),
                since: stamp(a.since),
                text: &a.text,
                link: &a.link,
            })
            .collect(),
    };
    let mut out = serde_json::to_vec_pretty(&body).expect("the alerts are JSON");
    out.push(b'\n');
    out
}

/// How the alerts reach a factory: `bytes` written as its
/// `state/industry/alerts.json`, as its user, whole or not at all.
pub trait Writer {
    fn write_alerts(
        &self,
        factory: &str,
        bytes: Vec<u8>,
    ) -> impl Future<Output = io::Result<Output>> + Send;
}

/// The host message an alert is sent as. Its id is
/// [`MESSAGE_PREFIX`], the kind and a hash of what makes it the same alert
/// from turn to turn ([`Alert::key`]; for a liveness alert, its part, since
/// every one links the factory's page), so a text that changes sets the same
/// message again. Level `warn`, which makes the factory's health `warn` as
/// the alerts file did. The text is cut to what tehas takes, and a link
/// tehas would refuse is left out.
pub fn message(a: &Alert) -> HostMessageSet {
    let same = match a.kind {
        Kind::Liveness => a.text.split(" is failing").next().unwrap_or(&a.text),
        _ => a.link.as_str(),
    };
    HostMessageSet {
        id: format!("{MESSAGE_PREFIX}{}-{:08x}", a.kind.word(), fnv(same)),
        level: HostMessageLevel::Warn,
        text: message_text(&a.text),
        link: host_message_link_ok(&a.link).then(|| a.link.clone()),
    }
}

/// FNV-1a, 32 bits: stable across releases and machines, which the
/// standard library's hasher is not.
fn fnv(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5, |h: u32, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// `text` as tehas keeps a host message's text, cut with an ellipsis when it
/// is longer than tehas takes. An alert's text is never empty.
fn message_text(text: &str) -> String {
    let max = factory_api::HOST_MESSAGE_TEXT_MAX;
    let folded: String = text
        .chars()
        .map(|c| {
            if c.is_control() || c == '\u{2028}' || c == '\u{2029}' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let kept = folded.trim_matches(' ');
    let cut = if kept.chars().count() > max {
        let mut c: String = kept.chars().take(max - 1).collect();
        c = c.trim_end_matches(' ').to_owned();
        c.push('…');
        c
    } else {
        kept.to_owned()
    };
    factory_api::host_message_text(&cut).unwrap_or_else(|| "Industry raised an alert.".to_owned())
}

/// Bring the factory's host messages in line with `alerts`: clear each of
/// industry's that no alert holds, then set each alert that is not shown as
/// it is. A message already shown as it is is not set again, so its time
/// stays when it was set. Fails closed: a list that cannot be read changes
/// nothing. Returns why it did not all go, or None.
async fn send_messages<B: Backend>(backend: &B, factory: &str, alerts: &[Alert]) -> Option<String> {
    let run = |args: Vec<String>| async move {
        match backend.run(factory, &args).await {
            Ok(out) if out.ok() => Ok(out),
            Ok(out) => Err(out.failure()),
            Err(e) => Err(e.to_string()),
        }
    };
    let shown = match run(host_message_list()).await {
        Ok(out) => match std::str::from_utf8(&out.stdout)
            .map_err(|_| "not UTF-8".to_owned())
            .and_then(|t| HostMessages::parse(t).map_err(|e| e.to_string()))
        {
            Ok(list) => list.messages,
            Err(e) => return Some(format!("host messages unreadable: {e}")),
        },
        Err(e) => return Some(format!("host messages unreadable: {e}")),
    };
    let mut wanted: Vec<HostMessageSet> = Vec::new();
    for a in alerts {
        let m = message(a);
        if !wanted.iter().any(|w| w.id == m.id) {
            wanted.push(m);
        }
    }
    let mut problems = Vec::new();
    for old in shown
        .iter()
        .filter(|m| m.id.starts_with(MESSAGE_PREFIX) && !wanted.iter().any(|w| w.id == m.id))
    {
        let Some(args) = host_message_clear(&old.id) else {
            continue;
        };
        if let Err(e) = run(args).await {
            problems.push(format!("{} not cleared: {e}", old.id));
        }
    }
    for m in wanted
        .iter()
        .filter(|m| !shown.iter().any(|s| m.shown_by(s)))
    {
        let result = match m.args() {
            Some(args) => run(args).await.map(|_| ()),
            None => Err("tehas would refuse it".to_owned()),
        };
        if let Err(e) = result {
            problems.push(format!("{} not set: {e}", m.id));
        }
    }
    (!problems.is_empty()).then(|| problems.join("; "))
}

/// Send every factory that answered this turn its alerts: its own, then
/// those of `liveness`, by factory. A factory in `memory.host_messages` gets
/// them as host messages; any other is written the alerts file, an empty
/// list when there are none. Returns the lines to log: a factory whose
/// alerts cannot be sent is said once, and again when they can.
pub async fn write_all<W: Writer + Backend + Sync>(
    writer: &W,
    memory: &mut Memory,
    liveness: &BTreeMap<String, Vec<Alert>>,
    now: Seconds,
) -> Vec<String> {
    let mut log = Vec::new();
    let due: Vec<(String, Vec<Alert>, bool)> = memory
        .answered
        .iter()
        .map(|name| {
            let mut alerts = memory
                .saved
                .alerts
                .get(name)
                .map(|w| w.alerts.clone())
                .unwrap_or_default();
            alerts.extend(liveness.get(name).into_iter().flatten().cloned());
            (name.clone(), alerts, memory.host_messages.contains(name))
        })
        .collect();
    let results = join_all(due.into_iter().map(|(name, alerts, messages)| async move {
        let problem = if messages {
            send_messages(writer, &name, &alerts)
                .await
                .map(|p| format!("host messages not sent: {p}"))
        } else {
            match writer.write_alerts(&name, file(&alerts, now)).await {
                Ok(out) if out.ok() => None,
                Ok(out) => Some(format!("{FILE} not written: {}", out.failure())),
                Err(e) => Some(format!("{FILE} not written: {e}")),
            }
        };
        (problem, name, messages)
    }))
    .await;
    for (problem, name, messages) in results {
        match problem {
            Some(p) => {
                if memory.unwritten.get(&name) != Some(&p) {
                    log.push(format!("{name}: {p}"));
                    memory.unwritten.insert(name, p);
                }
            }
            None => {
                if memory.unwritten.remove(&name).is_some() {
                    let what = if messages {
                        "host messages sent".to_owned()
                    } else {
                        format!("{FILE} written")
                    };
                    log.push(format!("{name}: {what} again"));
                }
            }
        }
    }
    log
}
