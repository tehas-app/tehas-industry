//! `industry init` (spec, "init"): the preflight, the answers, the machine
//! phase, the settings phase, then the units started and checked. A second
//! run finds everything done and changes nothing.

use settings::Settings;

use super::HostRunner;
use super::check;
use super::creds;
use super::front;
use super::machine;
use super::preflight;
use super::prompt::Prompt;
use super::release;
use super::settings_phase::{self, Needs};
use provision::create::{Runner, Step, run_steps};
use provision::layout::Answers;
use provision::layout::Layout;
use service_containers::names;

/// The loop's unit, which reads the App's key and ID from the shared layer.
const LOOP: &str = "industry-loop.service";

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// The machine is ready; these are what only a person can give.
    Waiting(Needs),
}

#[derive(Debug)]
pub enum Stop {
    /// The host or the settings cannot be used: nothing was changed by the
    /// part that found it.
    Settings(String),
    /// A step or the check failed.
    Failed(String),
}

fn answers<P: Prompt>(l: &Layout, preseed: Option<Answers>, p: &mut P) -> Result<Answers, Stop> {
    if let Some(a) = preseed {
        return Ok(a);
    }
    if let Some(a) = provision::layout::load(l).map_err(Stop::Settings)? {
        return Ok(a);
    }
    let url = p
        .line("The settings repository (git URL)", None)
        .map_err(|e| Stop::Settings(format!("init needs the settings repository: {e}")))?;
    let dir = p
        .line(
            "The directory in it with industry.toml (Enter for the root)",
            Some(""),
        )
        .unwrap_or_default();
    let text = format!(
        "settings_url = {}\n{}",
        toml_string(&url),
        if dir.trim().is_empty() {
            String::new()
        } else {
            format!("settings_dir = {}\n", toml_string(dir.trim()))
        }
    );
    provision::layout::parse(&text).map_err(Stop::Settings)
}

fn strs(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

fn toml_string(s: &str) -> String {
    toml::Value::String(s.to_owned()).to_string()
}

fn millwright_factories(s: &Settings) -> Option<Vec<String>> {
    s.millwright
        .as_ref()
        .map(|m| m.factories.keys().cloned().collect())
}

/// `init --units-only`: the units written from this program and the current
/// settings, read by systemd only when one changed. After every pull, so a
/// change to `[millwright] factories` reaches its unit's credential lines.
/// Settings that do not load stop it before any unit is written: a unit
/// written from them could drop millwright's lines it still needs. So does
/// a release whose program list cannot be read, the list the removal of a
/// left-behind program is decided from. True when a unit changed.
pub fn units_only<R: Runner>(r: &R, l: &Layout, say: &mut impl FnMut(&str)) -> Result<bool, Stop> {
    let a = provision::layout::load(l)
        .map_err(Stop::Settings)?
        .ok_or_else(|| Stop::Settings("no answers yet: run sudo industry init".to_owned()))?;
    let dir = settings_phase::settings_dir(l, &a);
    let loaded = settings_phase::load(l, &dir).map_err(Stop::Settings)?;
    let millwright = millwright_factories(&loaded.settings);
    let listed = release::host_programs().map_err(Stop::Failed)?;
    let changed = machine::write_units(l, &dir, millwright.as_deref()).map_err(Stop::Failed)?;
    part_link(l, say);
    front(r, l, say);
    take_away_left_behind(l, &listed, say);
    if changed {
        let reload = argv_owners::systemd_argv_no_unit("daemon-reload", &[]);
        run_steps(
            r,
            &[Step::new(
                "systemd: read the units",
                reload[0],
                strs(&reload[1..]),
            )],
            say,
        )
        .map_err(Stop::Failed)?;
    }
    Ok(changed)
}

/// Each program an earlier release put in place that `listed`, this
/// release's host programs, leaves out ([`release::left_behind`]), taken
/// away with the copy an upgrade kept of it as `.prev`. Every upgrade runs
/// `--units-only` from the program it puts in place, so this is where the
/// host stops holding them. While an upgrade is under way the `.prev` stays:
/// its check comes after this, and a rollback that misses one `.prev` stops
/// there, before the skills (#2868). The run after the next pull of the
/// settings takes it away. Each one taken away is said; one that cannot be
/// is said and stops nothing.
pub fn take_away_left_behind(l: &Layout, listed: &[&str], say: &mut impl FnMut(&str)) {
    let under_way = super::upgrade::under_way(l);
    for p in release::left_behind(listed) {
        let prev = (!under_way).then(|| format!("{p}.prev"));
        for name in std::iter::once(p.to_owned()).chain(prev) {
            let at = l.bin().join(&name);
            match std::fs::remove_file(&at) {
                Ok(()) => say(&format!(
                    "{}: taken away, since a host of this release does not run {p}",
                    at.display()
                )),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => say(&format!("{}: {e}", at.display())),
            }
        }
    }
}

/// The link for `tehas industry`. A link that cannot be made is said and
/// stops nothing: `industry` itself still runs.
fn part_link(l: &Layout, say: &mut impl FnMut(&str)) {
    match machine::write_part_link(l) {
        Ok(true) => say(&format!(
            "{}: a link to industry, for tehas industry",
            machine::PART_PROGRAM
        )),
        Ok(false) => {}
        Err(e) => say(&e),
    }
}

/// `tehas` on the host, the front of the tehas release industry pins, for
/// `tehas industry`. One that cannot be put in place is said and stops
/// nothing, as the link is.
fn front<R: Runner>(r: &R, l: &Layout, say: &mut impl FnMut(&str)) {
    let done = front::pinned().and_then(|pin| front::install(r, l, &pin, std::env::consts::ARCH));
    match done {
        Ok(Some(m)) => say(&m),
        Ok(None) => {}
        Err(e) => say(&e),
    }
}

pub fn run<R: HostRunner, P: Prompt>(
    r: &R,
    l: &Layout,
    preseed: Option<Answers>,
    p: &mut P,
    say: &mut impl FnMut(&str),
) -> Result<Outcome, Stop> {
    let facts = preflight::gather(r).map_err(Stop::Settings)?;
    let report = preflight::check(&facts, None, None);
    for w in &report.warnings {
        say(w);
    }
    if !report.problems.is_empty() {
        return Err(Stop::Settings(report.problems.join("\n")));
    }
    let a = answers(l, preseed, p)?;
    if provision::layout::load(l).map_err(Stop::Settings)?.as_ref() != Some(&a) {
        provision::layout::save(l, &a).map_err(Stop::Failed)?;
    }
    let dir = settings_phase::settings_dir(l, &a);
    let mut changed = machine::write_fix_files(l, &report.fixes).map_err(Stop::Failed)?;
    changed |= machine::write_units(l, &dir, None).map_err(Stop::Failed)?;
    part_link(l, say);
    front(r, l, say);
    machine::run(r, &machine::steps(l, &report, changed), say).map_err(Stop::Failed)?;

    let needs = settings_phase::run(r, l, &a, &facts, p, say).map_err(Stop::Settings)?;
    if needs.deploy_key.is_some() {
        return Ok(Outcome::Waiting(needs));
    }
    let loaded = settings_phase::load(l, &dir).map_err(Stop::Settings)?;
    let s = &loaded.settings;
    let millwright = millwright_factories(s);
    if millwright.is_some()
        && machine::write_units(l, &dir, millwright.as_deref()).map_err(Stop::Failed)?
    {
        changed = true;
        let reload = argv_owners::systemd_argv_no_unit("daemon-reload", &[]);
        run_steps(
            r,
            &[Step::new(
                "systemd: read the units",
                reload[0],
                strs(&reload[1..]),
            )],
            say,
        )
        .map_err(Stop::Failed)?;
    }
    if !needs.nothing() {
        return Ok(Outcome::Waiting(needs));
    }
    if let Some(domain) = &a.names {
        let bridge = settings::bridge::bridge(s).map_err(Stop::Settings)?;
        let sites = settings::view::Sites::of(s, bridge.0);
        names::apply(r, l, domain, bridge, &sites, say).map_err(Stop::Failed)?;
    } else if !s.developers.is_empty() {
        say(
            "the settings name developers, but with no answer `names` the gateway has no name on the tailnet for them",
        );
    }

    let stale = l.gateway_stale();
    let new_keys = stale.exists();
    let loop_stale = l.loop_stale();
    let loop_new = loop_stale.exists();
    // The units that read the shared layer, the loop among them.
    let shared = creds::readers(&creds::layer(None));
    let mut start = Vec::new();
    for u in check::running(s) {
        let on = argv_owners::systemd_argv("enable", &["--now"], u);
        start.push(
            Step::new(&format!("start {u}"), on[0], strs(&on[1..]))
                // Enabled is not enough: a unit that stopped is started again.
                .unless_cmd(
                    "sh",
                    &[
                        "-c",
                        &format!(
                            "systemctl is-enabled --quiet {u} && systemctl is-active --quiet {u}"
                        ),
                    ],
                ),
        );
        if changed {
            let again = argv_owners::systemd_argv("try-restart", &[], u);
            start.push(Step::new(
                &format!("restart {u} for its new unit"),
                again[0],
                strs(&again[1..]),
            ));
        } else if (new_keys && shared.contains(&u)) || (loop_new && u == LOOP) {
            let again = argv_owners::systemd_argv("try-restart", &[], u);
            start.push(Step::new(
                &format!("restart {u} for its new keys"),
                again[0],
                strs(&again[1..]),
            ));
        }
    }
    run_steps(r, &start, say).map_err(Stop::Failed)?;
    for (there, path) in [(new_keys, &stale), (loop_new, &loop_stale)] {
        if there {
            std::fs::remove_file(path)
                .map_err(|e| Stop::Failed(format!("{}: {e}", path.display())))?;
        }
    }
    check::run(r, l, s, say).map_err(|lines| Stop::Failed(lines.join("\n")))?;

    for name in s.factories.keys() {
        if check::found(r, name) == Ok(check::Found::Missing) {
            say(&format!("next: sudo industry factory create {name}"));
        }
    }
    Ok(Outcome::Done)
}
