//! The liveness check (spec `docs/specs/2026-11-06-liveness.md`): each turn
//! the loop asks whether the workshop's service and relay are active and not
//! restarting in a loop, whether each
//! factory's millwright finished a pass recently, and whether a message to
//! its chat has waited too long for an answer. It runs in the loop, so it
//! keeps running when the workshop is down.
//!
//! A part goes failing once and comes back once: the loop logs each change,
//! and keeps the last of them for the workshop to show in the chat. Each
//! failing part is also an alert on the page of each factory it affects
//! ([`factory_alerts`]), which does not need the workshop. Reading is
//! [`gather`]; deciding, [`verdicts`], [`step`] and [`factory_alerts`], is
//! pure.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use decision::Seconds;
use factory_api::factory::Output;
use serde::{Deserialize, Serialize};
use settings::Settings;
use wire::Beat;
pub use wire::{Alert, Part};

use crate::alerts;

/// The check's file in the loop's state directory. It is apart from
/// `memory.json` so that a part failing when the loop restarts is not
/// reported again.
pub const LIVENESS: &str = "liveness.json";

/// A message to a chat that has waited this long for pi's answer says the
/// chat is not answering. A pass reads a steer at its next step, so a
/// working chat answers well within it.
pub const ANSWER_MAX: Seconds = 30 * 60;

/// How many of the latest changes the snapshot carries for the workshop.
pub const ALERTS_KEPT: usize = 50;

/// The units in the workshop's container, by the part they are shown as.
pub const SERVICES: [(&str, &str); 2] = [
    ("workshop", "industry-workshop.service"),
    ("relay", "industry-workshop-relay.service"),
];

/// A service that systemd restarted this many times within
/// [`RESTART_WINDOW`] is failing, though it reads as active most of the time:
/// under `Restart=always` a unit that dies seconds after each start does.
pub const RESTARTS: u32 = 3;
/// The window [`RESTARTS`] are counted in: ten minutes.
pub const RESTART_WINDOW: Seconds = 10 * 60;

/// Where the workshop's session of `factory` keeps its [`Beat`], in its
/// container, whose workshop keeps its state in `state` ([`Probe::state`]).
pub fn beat_path(state: &str, factory: &str) -> String {
    format!("{state}/liveness/{factory}.json")
}

/// One of [`SERVICES`] as systemd says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Service {
    /// Its `ActiveState` is `active`.
    pub active: bool,
    /// Its `NRestarts`: how many times systemd restarted it on its own since
    /// it was last started by hand.
    pub restarts: u32,
}

/// What the loop read this turn. Each `Err` is why it could not read that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// Each of [`SERVICES`], in order.
    pub services: Vec<Result<Service, String>>,
    pub factories: Vec<FactoryReading>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactoryReading {
    pub name: String,
    /// `MW_PASS_MAX_AGE`, or what it falls back to, in seconds.
    pub max_age: Result<Seconds, String>,
    /// The text of the factory's liveness file.
    pub beat: Result<String, String>,
}

/// One part's state this turn: `failing` says why it fails, none when it
/// works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub part: String,
    /// The factory whose chat hears of it; none for all of them.
    pub factory: Option<String>,
    pub failing: Option<String>,
}

/// A service's `NRestarts` as read at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    pub at: Seconds,
    pub restarts: u32,
}

/// Each service's samples within [`RESTART_WINDOW`], oldest first, by unit.
/// `NRestarts` only counts up, so how often a unit restarts is the
/// difference between two reads of it.
pub type Restarts = BTreeMap<String, Vec<Sample>>;

/// A span of time, for a person: seconds under two minutes, else minutes.
fn span(s: Seconds) -> String {
    if s < 120 {
        format!("{s} s")
    } else {
        minutes(s)
    }
}

fn minutes(s: Seconds) -> String {
    let m = s / 60;
    if m == 1 {
        "1 min".to_owned()
    } else {
        format!("{m} min")
    }
}

/// Each part's verdict from what was read at `now`, with `seen`, the
/// services' earlier reads, brought up to `now`. Anything not read, or not
/// understood, fails: a check that cannot see a part does not call it
/// working. A service restarted [`RESTARTS`] times or more within
/// [`RESTART_WINDOW`] fails as restarting, however often it reads active.
pub fn verdicts(r: &Reading, seen: &mut Restarts, now: Seconds) -> Vec<Verdict> {
    let mut out = Vec::new();
    for (i, (part, unit)) in SERVICES.iter().enumerate() {
        let failing = match r.services.get(i) {
            Some(Ok(s)) => {
                let samples = seen.entry((*unit).to_owned()).or_default();
                // A count lower than the last was reset by a start by hand:
                // the reads before it count nothing more.
                if samples.last().is_some_and(|l| l.restarts > s.restarts) {
                    samples.clear();
                }
                samples.push(Sample {
                    at: now,
                    restarts: s.restarts,
                });
                samples.retain(|x| now - x.at <= RESTART_WINDOW);
                let first = samples.first().copied();
                let restarted = first.map_or(0, |f| s.restarts - f.restarts);
                if !s.active {
                    Some(format!("{unit} is not active"))
                } else if restarted >= RESTARTS {
                    let during = first.map_or(0, |f| now - f.at);
                    Some(format!(
                        "{unit} is restarting: systemd restarted it {restarted} times in {}",
                        span(during)
                    ))
                } else {
                    None
                }
            }
            Some(Err(e)) => Some(format!("could not ask whether {unit} is active: {e}")),
            None => Some(format!("could not ask whether {unit} is active")),
        };
        out.push(Verdict {
            part: (*part).to_owned(),
            factory: None,
            failing,
        });
    }
    for f in &r.factories {
        let beat = f.beat.clone().and_then(|text| {
            serde_json::from_str::<Beat>(&text)
                .map_err(|e| format!("its liveness file does not read: {e}"))
        });
        let millwright = match (&beat, &f.max_age) {
            (Err(e), _) | (_, Err(e)) => Some(e.clone()),
            (Ok(b), Ok(max)) => {
                let age = now - b.pass.unwrap_or(b.started);
                (age > *max).then(|| match b.pass {
                    Some(_) => format!(
                        "no pass finished for {}, more than MW_PASS_MAX_AGE, {}",
                        minutes(age),
                        minutes(*max)
                    ),
                    None => format!(
                        "no pass finished in the {} since its session started, more than MW_PASS_MAX_AGE, {}",
                        minutes(age),
                        minutes(*max)
                    ),
                })
            }
        };
        let chat = match &beat {
            Err(e) => Some(e.clone()),
            Ok(b) => b
                .waiting
                .map(|w| now - w)
                .filter(|waited| *waited > ANSWER_MAX)
                .map(|waited| {
                    format!(
                        "a message has waited {} for an answer, more than {}",
                        minutes(waited),
                        minutes(ANSWER_MAX)
                    )
                }),
        };
        for (what, failing) in [("millwright", millwright), ("chat", chat)] {
            out.push(Verdict {
                part: format!("{} {what}", f.name),
                factory: Some(f.name.clone()),
                failing,
            });
        }
    }
    out
}

/// A part that is failing: since when, and why, as last read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failing {
    pub since: Seconds,
    pub why: String,
    pub factory: Option<String>,
}

/// What the check keeps between turns, and across restarts in
/// [`LIVENESS`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub failing: BTreeMap<String, Failing>,
    /// The latest changes, oldest first, at most [`ALERTS_KEPT`].
    pub alerts: Vec<Alert>,
    /// The services' recent reads, for [`verdicts`]. Default: the file an
    /// older loop left, read once after an upgrade, has none.
    #[serde(default)]
    pub restarts: Restarts,
}

/// Takes this turn's verdicts at `now` into `state`, and says what changed:
/// a part that starts failing, once, and one that comes back, once. A part
/// still failing for a new reason is not news. A part no longer checked,
/// because its factory left `[workshop]`, comes back too.
pub fn step(state: &mut State, verdicts: &[Verdict], now: Seconds) -> Vec<String> {
    let mut alerts = Vec::new();
    for v in verdicts {
        match (&v.failing, state.failing.get_mut(&v.part)) {
            (Some(why), Some(f)) => f.why.clone_from(why),
            (Some(why), None) => {
                state.failing.insert(
                    v.part.clone(),
                    Failing {
                        since: now,
                        why: why.clone(),
                        factory: v.factory.clone(),
                    },
                );
                alerts.push(Alert {
                    at: now,
                    part: v.part.clone(),
                    factory: v.factory.clone(),
                    failing: true,
                    text: format!("{}: failing: {why}", v.part),
                });
            }
            (None, Some(_)) => {
                let f = state.failing.remove(&v.part).expect("it is there");
                alerts.push(Alert {
                    at: now,
                    part: v.part.clone(),
                    factory: f.factory,
                    failing: false,
                    text: format!("{}: working again after {}", v.part, minutes(now - f.since)),
                });
            }
            (None, None) => {}
        }
    }
    let gone: Vec<String> = state
        .failing
        .keys()
        .filter(|p| !verdicts.iter().any(|v| &v.part == *p))
        .cloned()
        .collect();
    for part in gone {
        let f = state.failing.remove(&part).expect("it is there");
        alerts.push(Alert {
            at: now,
            part: part.clone(),
            factory: f.factory,
            failing: false,
            text: format!("{part}: no longer checked"),
        });
    }
    let lines = alerts.iter().map(|a| a.text.clone()).collect();
    state.alerts.extend(alerts);
    let over = state.alerts.len().saturating_sub(ALERTS_KEPT);
    state.alerts.drain(..over);
    lines
}

/// Each part checked this turn, after [`step`] took the verdicts.
pub fn parts(state: &State, verdicts: &[Verdict]) -> Vec<Part> {
    verdicts
        .iter()
        .map(|v| {
            let f = state.failing.get(&v.part);
            Part {
                name: v.part.clone(),
                factory: v.factory.clone(),
                failing_since: f.map(|f| f.since),
                why: f.map(|f| f.why.clone()),
            }
        })
        .collect()
}

/// The part the settings pull shows as (tehas-app/tehas-industry#3458):
/// failing while the pull keeps a refused commit out of the checkout.
pub const PULL: &str = "settings pull";

/// Why the part fails, wherever the loop says it: its log, the chat of each
/// factory, the workshop's status and `industry status --json`. A refusal's
/// problems can name any factory and quote its settings, so they are said on
/// the host alone, by `industry status` and the pull's journal.
pub const PULL_WHY: &str = "a merged change is held back; `industry status` on the host says why";

/// The settings pull's alert on a factory's page, as [`PULL_WHY`] says no
/// more than that.
pub const PULL_ALERT: &str =
    "Industry's liveness check: settings pull is failing. `industry status` on the host says why.";

/// The settings pull's verdict this turn. `refused` says whether the pull
/// keeps a refusal, one that does not read among them, and nothing of what
/// is in it. With none, the part works, and is checked only while `state`
/// holds it failing, so it is said to work again once and a host whose pull
/// refuses nothing shows no such part.
pub fn pull_verdict(state: &State, refused: bool) -> Option<Verdict> {
    (refused || state.failing.contains_key(PULL)).then(|| Verdict {
        part: PULL.to_owned(),
        factory: None,
        failing: refused.then(|| PULL_WHY.to_owned()),
    })
}

/// The failing parts as alerts on the pages of the factories they affect,
/// by factory: a part of one factory on that factory's page, and one of no
/// single factory, such as the workshop's service, on the page of each of
/// `workshop`, the factories of `[workshop]`. The settings pull ([`PULL`])
/// holds back every factory's settings, so it goes on the page of each of
/// `all`, the factories of the settings, as [`PULL_ALERT`] alone. `page` is where a factory's
/// alert points; a factory without one is left out. They reach each factory
/// as host messages (`alerts::write_all`), so a failure shows there while
/// the workshop, which shows it in the chat, is down.
pub fn factory_alerts(
    state: &State,
    workshop: &[String],
    all: &[String],
    page: impl Fn(&str) -> Option<String>,
) -> BTreeMap<String, Vec<alerts::Alert>> {
    let mut out: BTreeMap<String, Vec<alerts::Alert>> = BTreeMap::new();
    for (part, f) in &state.failing {
        let on: Vec<&String> = match &f.factory {
            Some(name) => vec![name],
            None if part == PULL => all.iter().collect(),
            None => workshop.iter().collect(),
        };
        let text = if part == PULL {
            PULL_ALERT.to_owned()
        } else {
            format!("Industry's liveness check: {part} is failing: {}.", f.why)
        };
        for name in on {
            let Some(link) = page(name) else {
                continue;
            };
            out.entry(name.clone()).or_default().push(alerts::Alert {
                kind: alerts::Kind::Liveness,
                since: f.since,
                text: text.clone(),
                link,
            });
        }
    }
    for list in out.values_mut() {
        list.sort_by(|a, b| b.since.cmp(&a.since).then(a.text.cmp(&b.text)));
    }
    out
}

/// A command in the workshop's container, as root. The container is the
/// host's to name, so the caller gives the probe (industry's
/// `WorkshopProbe`).
pub trait Probe {
    /// Where the workshop keeps its state in its container.
    fn state(&self) -> &str;
    fn exec(&self, args: &[String]) -> impl Future<Output = io::Result<Output>> + Send;
}

/// The text of the file at `path` in the workshop's container, or why there is
/// none: the container was not asked, or the read there failed.
pub async fn file<P: Probe>(probe: &P, path: String) -> Result<String, String> {
    match probe.exec(&["cat".to_owned(), path]).await {
        Ok(o) if o.ok() => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
        Ok(o) => Err(o.failure()),
        Err(e) => Err(e.to_string()),
    }
}

/// What the check reads this turn, of the factories of `[workshop]`. None
/// without `[workshop]`: there is nothing to check.
pub async fn gather<P: Probe>(probe: &P, settings: &Settings) -> Option<Reading> {
    let workshop = settings.workshop.as_ref()?;
    let units: Vec<&str> = SERVICES.iter().map(|(_, unit)| *unit).collect();
    let args: Vec<String> =
        argv_owners::systemd_argv_units("show", &["--property=ActiveState,NRestarts"], &units)
            .into_iter()
            .map(str::to_owned)
            .collect();
    let services = match probe.exec(&args).await {
        Err(e) => vec![Err(e.to_string()); SERVICES.len()],
        Ok(out) if !out.ok() => vec![Err(out.failure()); SERVICES.len()],
        Ok(out) => read_show(&String::from_utf8_lossy(&out.stdout)),
    };
    let mut factories = Vec::new();
    for name in &workshop.factories {
        let max_age = max_age(settings, name, workshop.pass_minutes);
        let beat = file(probe, beat_path(probe.state(), name)).await;
        let beat = beat.map_err(|why| format!("its liveness file does not read: {why}"));
        factories.push(FactoryReading {
            name: name.clone(),
            max_age,
            beat,
        });
    }
    Some(Reading {
        services,
        factories,
    })
}

/// `systemctl show --property=ActiveState,NRestarts` of each of
/// [`SERVICES`]: a block of `Key=value` lines a unit, in the order asked,
/// with a blank line between. A block without both, or a count that is no
/// number, does not read.
pub fn read_show(text: &str) -> Vec<Result<Service, String>> {
    let blocks: Vec<&str> = text
        .trim()
        .split("\n\n")
        .filter(|b| !b.trim().is_empty())
        .collect();
    if blocks.len() != SERVICES.len() {
        return vec![
            Err(format!(
                "systemctl show printed {} units, not {}",
                blocks.len(),
                SERVICES.len()
            ));
            SERVICES.len()
        ];
    }
    blocks
        .iter()
        .map(|block| {
            let get = |key: &str| {
                block
                    .lines()
                    .find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))
            };
            let active = get("ActiveState").ok_or("systemctl show printed no ActiveState")?;
            let restarts = get("NRestarts").ok_or("systemctl show printed no NRestarts")?;
            let restarts = restarts
                .parse()
                .map_err(|_| format!("NRestarts {restarts:?} is not a count"))?;
            Ok(Service {
                active: active == "active",
                restarts,
            })
        })
        .collect()
}

/// The factory's `MW_PASS_MAX_AGE`, read again each turn as the settings are.
fn max_age(settings: &Settings, name: &str, pass_minutes: u32) -> Result<Seconds, String> {
    let f = settings
        .factories
        .get(name)
        .ok_or_else(|| format!("factories/{name}: missing"))?;
    let path = f.dir.join("millwright.env");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let schedule = settings::schedule(name, &text, pass_minutes).map_err(|p| p.join("; "))?;
    settings::pass_max_age(name, &text, &schedule).map(Seconds::from)
}

/// The check's state as the loop left it in `dir`. A file that does not
/// read starts the check afresh, so a part failing now is reported once
/// more; the loop's limits matter more than that.
pub fn load(dir: &Path) -> Result<State, String> {
    let path = dir.join(LIVENESS);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
