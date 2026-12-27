//! What `industry doctor` says of the factories' archives: each has a timer and
//! a service of its own, which nobody looks at while they fail each day. It
//! reads what systemd keeps of the two and what the last good run kept
//! ([`provision::read_state`]), and starts nothing.
//!
//! systemd forgets a failure when the host starts again and when a person resets
//! it, so the age of the last good archive counts by itself ([`overdue`]).

use std::collections::BTreeSet;
use std::path::Path;
use std::time::SystemTime;

use provision::create::Runner;
use provision::layout::Layout;
use settings::Settings;

/// What systemd is asked of a factory's timer and service.
const ASKED: &str = "--property=LoadState,ActiveState,UnitFileState,Result,ExecMainStatus,\
                     ExecMainExitTimestamp,ActiveEnterTimestamp,LastTriggerUSec,\
                     NextElapseUSecRealtime";

const HOUR: u64 = 60 * 60;
/// The age at which the last good archive of a daily timer is too old.
const LATE: u64 = 48 * HOUR;
/// How long after its timer came on a run that the host slept through comes at
/// the latest: the timer spreads its runs over four hours.
const CAUGHT_UP: u64 = 5 * HOUR;
/// The same for a timer's very first run: a day more.
const FIRST_RUN: u64 = 29 * HOUR;

fn now() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs())
}

/// `at` as a person reads it, empty for what is no date.
fn stamp(at: u64) -> String {
    i64::try_from(at).map(wire::stamp).unwrap_or_default()
}

/// What is on record of a factory's archive.
#[derive(Clone, Copy)]
struct Record {
    /// The last good one: by the run itself, or by a release that kept only when
    /// it last fetched the analytics.
    good: Option<u64>,
    age: Age,
}

/// From when an archive is late.
#[derive(Clone, Copy)]
enum Age {
    /// The last good run.
    Good(u64),
    /// None was good since this release first tried.
    Tried(u64),
    /// No run of a release that keeps these times is on record.
    NotYet,
    /// The record does not read, or cannot be true.
    Unknown,
}

/// A timer or a service as `systemctl show` prints it.
pub(crate) struct Unit<'a>(pub(crate) &'a str);

impl Unit<'_> {
    pub(crate) fn get(&self, key: &str) -> &str {
        let of = |l| str::strip_prefix(l, key)?.strip_prefix('=');
        self.0.lines().find_map(of).unwrap_or_default()
    }

    /// A time of [`ASKED`], None when there is none.
    fn time(&self, key: &str) -> Option<u64> {
        self.get(key).strip_prefix('@')?.parse().ok()
    }

    /// Whether the service works now.
    fn runs(&self) -> bool {
        !matches!(self.get("ActiveState"), "inactive" | "failed")
    }
}

/// The timer and the service in the answer, which has a blank line between.
fn both(text: &str) -> Option<(Unit<'_>, Unit<'_>)> {
    let (timer, service) = text.trim().split_once("\n\n")?;
    let there = |u: &Unit<'_>| !u.get("LoadState").is_empty() && !u.get("ActiveState").is_empty();
    let (timer, service) = (Unit(timer), Unit(service.trim()));
    (there(&timer) && there(&service) && !service.get("Result").is_empty())
        .then_some((timer, service))
}

/// The timer and the service of the factory `name`.
fn units(name: &str) -> (String, String) {
    let unit = |kind| format!("industry-archive@{name}.{kind}");
    (unit("timer"), unit("service"))
}

/// What systemd says of the two, empty when it does not answer.
fn shown<R: Runner>(r: &R, timer: &str, service: &str) -> String {
    let show =
        argv_owners::systemd_argv_units("show", &["--timestamp=unix", ASKED], &[timer, service]);
    let args: Vec<String> = show[1..].iter().map(|a| (*a).to_owned()).collect();
    match r.ask(show[0], &args) {
        Ok(o) if o.ok() => String::from_utf8_lossy(&o.stdout).into_owned(),
        _ => String::new(),
    }
}

/// The failure of a host without `[archive]` that has a factory's timer on, as
/// when nobody put the section back after an upgrade: each run of it fails, and
/// no factory is archived. A host that never archived has none on.
fn on_without<R: Runner>(r: &R, s: &Settings, say: &mut impl FnMut(&str)) -> Option<String> {
    let mut on = Vec::new();
    for name in s.factories.keys() {
        let (timer, service) = units(name);
        match both(&shown(r, &timer, &service)) {
            Some((t, _))
                if t.get("ActiveState") == "active" || t.get("UnitFileState") == "enabled" =>
            {
                on.push(timer);
            }
            Some(_) => {}
            None => say(&format!(
                "factory {name}: whether {timer} is on is not known (systemctl show {timer} {service})"
            )),
        }
    }
    let on = (!on.is_empty()).then(|| on.join(" "))?;
    Some(format!(
        "industry.toml has no [archive], so no factory of this host is archived, and each run of a timer that is on fails: {on}. Put [archive] back, or switch them off: sudo systemctl disable --now {on}"
    ))
}

/// Whether the unit `name` is masked by a link of the host's.
fn masked(l: &Layout, name: &str) -> bool {
    std::fs::read_link(l.units().join(name)).is_ok_and(|to| to == Path::new("/dev/null"))
}

/// Where the timers that start with the host are linked.
const WANTS: &str = "timers.target.wants";

/// The project of an archive timer's name.
fn project_of(timer: &str) -> Option<&str> {
    timer
        .strip_prefix("industry-archive@")?
        .strip_suffix(".timer")
}

/// The failures of the archive timers that are on for a project the settings do
/// not have, as when a factory was taken out of them: each run of one fails. On
/// is one that runs, and one that starts with the host. A factory the settings
/// refuse is still one of theirs.
fn strays<R: Runner>(r: &R, l: &Layout, s: &Settings, say: &mut impl FnMut(&str)) -> Vec<String> {
    let list = argv_owners::systemd_argv_units(
        "list-units",
        &["--all", "--plain", "--no-legend", "--full"],
        &["industry-archive@*.timer"],
    );
    let args: Vec<String> = list[1..].iter().map(|a| (*a).to_owned()).collect();
    let text = match r.ask(list[0], &args) {
        Ok(o) if o.ok() => String::from_utf8_lossy(&o.stdout).into_owned(),
        _ => {
            say(&format!(
                "which archive timers run is not known ({})",
                list.join(" ")
            ));
            String::new()
        }
    };
    let mut on = BTreeSet::new();
    for line in text.lines() {
        // A unit that failed has a mark before its name.
        let mut words = line
            .split_whitespace()
            .skip_while(|w| project_of(w).is_none());
        if let (Some(timer), Some("active")) = (words.next(), words.nth(1)) {
            on.insert(timer.to_owned());
        }
    }
    let links = std::fs::read_dir(l.units().join(WANTS))
        .into_iter()
        .flatten();
    let names = links
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok());
    on.extend(names.filter(|name| project_of(name).is_some() && !masked(l, name)));
    on.iter()
        .filter_map(|timer| Some((timer, project_of(timer)?)))
        .filter(|(_, name)| !s.factories.contains_key(*name) && !s.refused.contains_key(*name))
        .map(|(timer, name)| {
            let (timer, name) = (provision::entry(timer), provision::entry(name));
            format!(
                "{timer} is on, and the settings have no factory {name}, so each of its runs fails: sudo systemctl disable --now {timer}"
            )
        })
        .collect()
}

/// Each factory's archive, where the settings have `[archive]`. A run that
/// failed fails the check, and so does a last good one that is too old and a
/// timer that is to run and does not. A timer nobody switched on is said, and so
/// is what a run that did not fail left undone. A timer of no factory
/// ([`strays`]) fails the check with `[archive]` and without.
pub(crate) fn check<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    failed: &mut Vec<String>,
    say: &mut impl FnMut(&str),
) {
    failed.extend(strays(r, l, s, say));
    let Some(archive) = &s.archive else {
        failed.extend(on_without(r, s, say));
        return;
    };
    for name in s.factories.keys() {
        let kept = record_of(&archive.dir, name, say);
        let (timer, service) = units(name);
        let text = shown(r, &timer, &service);
        let Some((t, run)) = both(&text) else {
            failed.push(format!(
                "factory {name}: cannot read the state of its archive (systemctl show {timer} {service})"
            ));
            continue;
        };
        if let Some(line) = timer_off(name, &timer, &t, say) {
            failed.push(line);
        }
        // With its timer off nothing runs it each day, and that is said above.
        if t.get("ActiveState") != "active" {
            continue;
        }
        if run.get("LoadState") == "masked" {
            failed.push(format!(
                "factory {name}: {service} is masked, so its timer archives nothing: sudo systemctl unmask {service}"
            ));
            continue;
        }
        let line = last_failed(name, &service, &run, kept.good)
            .or_else(|| overdue(name, (&t, &run), kept, say));
        failed.extend(line);
    }
}

/// What is on record of the archive of `name`, with what its last good run left
/// undone said. A time that is still to come hides nothing: it is said, and what
/// systemd keeps counts alone.
fn record_of(dir: &Path, name: &str, say: &mut impl FnMut(&str)) -> Record {
    let last = match last_good(dir, name) {
        Ok(last) => last,
        Err(e) => {
            say(&format!(
                "factory {name}: when it was last archived is not known: {e}"
            ));
            let (good, age) = (None, Age::Unknown);
            return Record { good, age };
        }
    };
    for line in &last.left {
        say(&format!(
            "factory {name}: its last archive did not fail, and said: {}",
            provision::entry(line)
        ));
    }
    let mut can_be = |at: u64, what: &str, anew: &str| {
        if at <= now().saturating_add(HOUR) {
            return true;
        }
        let is = match stamp(at) {
            date if date.is_empty() => format!("{at}, which is no date"),
            date => format!("{date}, which is still to come"),
        };
        say(&format!(
            "factory {name}: the time on record of its {what} cannot be true: {is}. The next {anew} writes it anew ({})",
            provision::state_path(dir, name).display()
        ));
        false
    };
    if let Some(at) = last.archived {
        return match can_be(at, "last good archive", "good one") {
            true => Record {
                good: Some(at),
                age: Age::Good(at),
            },
            false => Record {
                good: None,
                age: Age::Unknown,
            },
        };
    }
    let good = last
        .fetched
        .filter(|at| can_be(*at, "last good archive", "good one"));
    let age = match last.tried {
        None => Age::NotYet,
        Some(at) if can_be(at, "first try", "run") => Age::Tried(at),
        Some(_) => Age::Unknown,
    };
    Record { good, age }
}

/// The failure of an archive whose last good run is older than [`LATE`], whatever
/// systemd says of the last run. One that was never good counts from its first
/// try, which the run itself keeps once, so no update of industry begins the time
/// again. Until it is late it is said, and so is one that has no try on record,
/// as after the update from a release that kept none.
///
/// A host that was off is no failure: its timer brings the run it slept through
/// within [`CAUGHT_UP`], and until then it is said. A run that began after the
/// one that counts, by the time systemd keeps on the disk for the timer, was not
/// good, so that one fails however short the host is up. One that runs now is
/// said too.
fn overdue(
    name: &str,
    (t, run): (&Unit<'_>, &Unit<'_>),
    kept: Record,
    say: &mut impl FnMut(&str),
) -> Option<String> {
    let (_, service) = units(name);
    let on = t.time("ActiveEnterTimestamp");
    let last = t.time("LastTriggerUSec");
    // A timer that never started a run has none to make up for.
    let within = match last {
        None => FIRST_RUN,
        Some(_) => CAUGHT_UP,
    };
    let next = match t.time("NextElapseUSecRealtime").map(stamp) {
        Some(at) if !at.is_empty() => format!("at {at}"),
        _ => format!("within {} hours of its start", FIRST_RUN / HOUR),
    };
    let (since, words) = match (kept.age, kept.good) {
        (Age::Unknown, _) => return None,
        (Age::NotYet, _) => {
            let last = match last.map(stamp) {
                Some(at) if !at.is_empty() => {
                    format!("its timer last started one at {at} (journalctl -u {service}) and")
                }
                _ => "its timer".to_owned(),
            };
            say(&format!(
                "factory {name}: no archive is on record yet, as when its timer is new or industry was updated: {last} brings the next one {next}"
            ));
            return None;
        }
        (Age::Good(at), _) => (at, format!("no good archive since {}", stamp(at))),
        (Age::Tried(at), Some(good)) => (at, format!("no good archive since {}", stamp(good))),
        (Age::Tried(at), None) => {
            let words = "no good archive is on record, and the first try was at";
            (at, format!("{words} {}", stamp(at)))
        }
    };
    let now = now();
    let late = now.saturating_sub(since) > LATE;
    if !late && matches!(kept.age, Age::Good(_)) {
        return None;
    }
    if run.runs() {
        say(&format!(
            "factory {name}: {words}. One runs now: journalctl -fu {service}"
        ));
        return None;
    }
    if !late {
        say(&format!(
            "factory {name}: {words} (journalctl -u {service}). Its timer brings the next one {next}"
        ));
        return None;
    }
    let tried = last.is_some_and(|at| at > since + HOUR);
    if !tried && on.is_some_and(|on| now.saturating_sub(on) < within) {
        let on = on.map(stamp).unwrap_or_default();
        say(&format!(
            "factory {name}: {words}. Its timer came on at {on}, as after the host was off, and brings the next one {next}"
        ));
        return None;
    }
    Some(format!(
        "factory {name}: {words}: journalctl -u {service} says why. With that put right, sudo systemctl start {service} archives it at once"
    ))
}

/// What the last good run kept. The file is another user's, so what is no
/// plain file is not opened.
fn last_good(dir: &Path, name: &str) -> Result<provision::ArchiveState, String> {
    let at = provision::state_path(dir, name);
    match std::fs::symlink_metadata(&at) {
        Ok(m) if !m.is_file() => Err(format!("{} is no plain file", at.display())),
        _ => provision::read_state(dir, name),
    }
}

/// The failure of a timer that is to run and does not. One that nobody
/// switched on, or that the next start of the host leaves off, is said.
fn timer_off(name: &str, timer: &str, t: &Unit<'_>, say: &mut impl FnMut(&str)) -> Option<String> {
    if t.get("LoadState") == "not-found" {
        return Some(format!(
            "factory {name}: this host has no {timer}, so nothing archives it each day: sudo industry init --units-only, then sudo systemctl enable --now {timer}"
        ));
    }
    let unmask = match t.get("UnitFileState") {
        "masked-runtime" => Some("unmask --runtime"),
        "masked" => Some("unmask"),
        _ => (t.get("LoadState") == "masked").then_some("unmask"),
    };
    if let Some(unmask) = unmask {
        say(&format!(
            "factory {name}: {timer} is masked, so its history is archived only by hand and before an upgrade: sudo systemctl {unmask} {timer}, then sudo systemctl enable --now {timer}"
        ));
        return None;
    }
    match (
        t.get("ActiveState") == "active",
        t.get("UnitFileState") == "enabled",
    ) {
        (true, true) => None,
        (true, false) => {
            say(&format!(
                "factory {name}: {timer} runs and is not enabled, so it is off after the host's next start: sudo systemctl enable {timer}"
            ));
            None
        }
        (false, true) => Some(format!(
            "factory {name}: {timer} is enabled and does not run, so nothing archives it each day (systemctl status {timer}): sudo systemctl start {timer}"
        )),
        (false, false) => {
            say(&format!(
                "factory {name}: [archive] is set and {timer} is off, so its history is archived only by hand and before an upgrade: sudo systemctl enable --now {timer}"
            ));
            None
        }
    }
}

/// The failure of the service's last run, None when it did not fail, when it
/// runs now, or when a good run, by hand or before an upgrade, began after it
/// (`good`).
fn last_failed(name: &str, service: &str, run: &Unit<'_>, good: Option<u64>) -> Option<String> {
    let result = run.get("Result");
    let ended = run.time("ExecMainExitTimestamp");
    let cured = matches!((good, ended), (Some(good), Some(ended)) if good >= ended);
    if result == "success" || run.runs() || cured {
        return None;
    }
    let how = match (result, run.get("ExecMainStatus")) {
        ("exit-code", code) if !code.is_empty() => format!("exit {code}"),
        _ => result.to_owned(),
    };
    let since = match good {
        Some(at) => format!("none was good since {}", stamp(at)),
        None => "no good one is on record".to_owned(),
    };
    Some(format!(
        "factory {name}: its last archive failed ({how}), and {since}: journalctl -u {service} says why. With that put right, sudo systemctl start {service} archives it at once"
    ))
}
