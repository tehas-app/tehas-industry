//! The liveness check (spec `docs/specs/2026-11-06-liveness.md`): each turn
//! the loop asks whether the workshop's service and relay are active, whether each
//! factory's millwright finished a pass recently, and whether a message to
//! its chat has waited too long for an answer. It runs in the loop, so it
//! keeps running when the workshop is down.
//!
//! A part goes failing once and comes back once: the loop logs each change,
//! and keeps the last of them for the workshop to show in the chat. Reading is
//! [`gather`]; deciding, [`verdicts`] and [`step`], is pure.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use decision::Seconds;
use serde::{Deserialize, Serialize};
use settings::Settings;

use crate::backend::Output;
use crate::workshop::{CONTAINER, STATE};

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

/// What the workshop's session of one factory writes in
/// `<workshop state>/liveness/<factory>.json`. Each time is in seconds since
/// the epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Beat {
    /// When the session started.
    pub started: Seconds,
    /// When its last pass settled, whatever the pass found.
    pub pass: Option<Seconds>,
    /// Since when an administrator's message has waited for an answer.
    pub waiting: Option<Seconds>,
}

/// Where the workshop's session of `factory` keeps its [`Beat`], in its container.
pub fn beat_path(factory: &str) -> String {
    format!("{STATE}/liveness/{factory}.json")
}

/// What the loop read this turn. Each `Err` is why it could not read that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// Each of [`SERVICES`], in order: whether it is active.
    pub services: Vec<Result<bool, String>>,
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

fn minutes(s: Seconds) -> String {
    let m = s / 60;
    if m == 1 {
        "1 min".to_owned()
    } else {
        format!("{m} min")
    }
}

/// Each part's verdict from what was read at `now`. Anything not read, or
/// not understood, fails: a check that cannot see a part does not call it
/// working.
pub fn verdicts(r: &Reading, now: Seconds) -> Vec<Verdict> {
    let mut out = Vec::new();
    for (i, (part, unit)) in SERVICES.iter().enumerate() {
        let failing = match r.services.get(i) {
            Some(Ok(true)) => None,
            Some(Ok(false)) => Some(format!("{unit} is not active")),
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

/// A part went failing or came back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    pub at: Seconds,
    pub part: String,
    /// The factory whose chat hears of it; none for all of them.
    pub factory: Option<String>,
    pub failing: bool,
    pub text: String,
}

/// What the check keeps between turns, and across restarts in
/// [`LIVENESS`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub failing: BTreeMap<String, Failing>,
    /// The latest changes, oldest first, at most [`ALERTS_KEPT`].
    pub alerts: Vec<Alert>,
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

/// One part as `industry status` and the landing page show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    pub factory: Option<String>,
    /// Since when it has failed; none while it works.
    pub failing_since: Option<Seconds>,
    pub why: Option<String>,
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

/// A command in the workshop's container, as root.
pub trait Probe {
    fn exec(&self, args: &[String]) -> impl Future<Output = io::Result<Output>> + Send;
}

/// `incus exec <workshop> -- <args>`.
pub fn exec_args(args: &[String]) -> Vec<String> {
    let mut out = vec!["exec".to_owned(), CONTAINER.to_owned(), "--".to_owned()];
    out.extend(args.iter().cloned());
    out
}

/// What the check reads this turn, of the factories of `[workshop]`. None
/// without `[workshop]`: there is nothing to check.
pub async fn gather<P: Probe>(probe: &P, settings: &Settings) -> Option<Reading> {
    let workshop = settings.workshop.as_ref()?;
    let mut args = vec!["systemctl".to_owned(), "is-active".to_owned()];
    args.extend(SERVICES.iter().map(|(_, unit)| (*unit).to_owned()));
    // `is-active` prints a word a unit and exits other than 0 when any is
    // not active, so the words are what is read.
    let services = match probe.exec(&args).await {
        Err(e) => vec![Err(e.to_string()); SERVICES.len()],
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            let words: Vec<&str> = text.lines().map(str::trim).collect();
            if words.len() == SERVICES.len() {
                words.iter().map(|w| Ok(*w == "active")).collect()
            } else {
                vec![Err(out.failure()); SERVICES.len()]
            }
        }
    };
    let mut factories = Vec::new();
    for name in &workshop.factories {
        let max_age = max_age(settings, name, workshop.pass_minutes);
        let cat = ["cat".to_owned(), beat_path(name)];
        let beat = match probe.exec(&cat).await {
            Ok(out) if out.ok() => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
            Ok(out) => Err(format!(
                "its liveness file does not read: {}",
                out.failure()
            )),
            Err(e) => Err(format!("its liveness file does not read: {e}")),
        };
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
