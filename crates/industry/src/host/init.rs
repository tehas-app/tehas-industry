//! `industry init` (spec, "init"): the preflight, the answers, the machine
//! phase, the settings phase, then the units started and checked. A second
//! run finds everything done and changes nothing.

use settings::Settings;

use super::answers::{self, Answers};
use super::check;
use super::creds;
use super::layout::Layout;
use super::machine;
use super::names;
use super::preflight;
use super::prompt::Prompt;
use super::settings_phase::{self, Needs};
use crate::create::{Runner, Step, run_steps};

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
    if let Some(a) = answers::load(l).map_err(Stop::Settings)? {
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
    answers::parse(&text).map_err(Stop::Settings)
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
/// written from them could drop millwright's lines it still needs. True
/// when a unit changed.
pub fn units_only<R: Runner>(r: &R, l: &Layout, say: &mut impl FnMut(&str)) -> Result<bool, Stop> {
    let a = answers::load(l)
        .map_err(Stop::Settings)?
        .ok_or_else(|| Stop::Settings("no answers yet: run sudo industry init".to_owned()))?;
    let dir = settings_phase::settings_dir(l, &a);
    let s = settings_phase::load(&dir).map_err(Stop::Settings)?;
    let millwright = millwright_factories(&s);
    let changed = machine::write_units(l, &dir, millwright.as_deref()).map_err(Stop::Failed)?;
    if changed {
        run_steps(
            r,
            &[Step::new(
                "systemd: read the units",
                "systemctl",
                vec!["daemon-reload".to_owned()],
            )],
            say,
        )
        .map_err(Stop::Failed)?;
    }
    Ok(changed)
}

pub fn run<R: Runner, P: Prompt>(
    r: &R,
    l: &Layout,
    preseed: Option<Answers>,
    p: &mut P,
    say: &mut impl FnMut(&str),
) -> Result<Outcome, Stop> {
    let facts = preflight::gather(r).map_err(Stop::Settings)?;
    let report = preflight::check(&facts, None);
    if !report.problems.is_empty() {
        return Err(Stop::Settings(report.problems.join("\n")));
    }
    let a = answers(l, preseed, p)?;
    if answers::load(l).map_err(Stop::Settings)?.as_ref() != Some(&a) {
        answers::save(l, &a).map_err(Stop::Failed)?;
    }
    let dir = settings_phase::settings_dir(l, &a);
    let mut changed = machine::write_fix_files(l, &report.fixes).map_err(Stop::Failed)?;
    changed |= machine::write_units(l, &dir, None).map_err(Stop::Failed)?;
    run_steps(r, &machine::steps(l, &report, changed), say).map_err(Stop::Failed)?;

    let needs = settings_phase::run(r, l, &a, &facts, p, say).map_err(Stop::Settings)?;
    if needs.deploy_key.is_some() {
        return Ok(Outcome::Waiting(needs));
    }
    let s = settings_phase::load(&dir).map_err(Stop::Settings)?;
    let millwright = millwright_factories(&s);
    if millwright.is_some()
        && machine::write_units(l, &dir, millwright.as_deref()).map_err(Stop::Failed)?
    {
        changed = true;
        run_steps(
            r,
            &[Step::new(
                "systemd: read the units",
                "systemctl",
                vec!["daemon-reload".to_owned()],
            )],
            say,
        )
        .map_err(Stop::Failed)?;
    }
    if !needs.nothing() {
        return Ok(Outcome::Waiting(needs));
    }
    if let Some(domain) = &a.names {
        let bridge = settings_phase::bridge(&s).map_err(Stop::Settings)?;
        let chat = s.foreman.as_ref().map(names::ForemanNames::from);
        let gateway = names::gateway_site(&s);
        names::apply(r, l, domain, bridge, chat.as_ref(), gateway, say).map_err(Stop::Failed)?;
    } else if !s.developers.is_empty() {
        say(
            "the settings name developers, but with no answer `names` the gateway has no name on the tailnet for them",
        );
    }

    let stale = l.gateway_stale();
    let new_keys = stale.exists();
    let gateway = creds::readers(&creds::layer(None));
    let mut start = Vec::new();
    for u in check::running(&s) {
        start.push(
            Step::new(
                &format!("start {u}"),
                "systemctl",
                vec!["enable".to_owned(), "--now".to_owned(), u.to_owned()],
            )
            // Enabled is not enough: a unit that stopped is started again.
            .unless_cmd(
                "sh",
                &[
                    "-c",
                    &format!("systemctl is-enabled --quiet {u} && systemctl is-active --quiet {u}"),
                ],
            ),
        );
        if changed {
            start.push(Step::new(
                &format!("restart {u} for its new unit"),
                "systemctl",
                vec!["try-restart".to_owned(), u.to_owned()],
            ));
        } else if new_keys && gateway.contains(&u) {
            start.push(Step::new(
                &format!("restart {u} for its new keys"),
                "systemctl",
                vec!["try-restart".to_owned(), u.to_owned()],
            ));
        }
    }
    run_steps(r, &start, say).map_err(Stop::Failed)?;
    if new_keys {
        std::fs::remove_file(&stale)
            .map_err(|e| Stop::Failed(format!("{}: {e}", stale.display())))?;
    }
    check::run(r, l, &s, say).map_err(|lines| Stop::Failed(lines.join("\n")))?;

    for name in s.factories.keys() {
        let there = r
            .ask("incus", &["info".to_owned(), name.clone()])
            .is_ok_and(|o| o.ok());
        if !there {
            say(&format!("next: sudo industry factory create {name}"));
        }
    }
    Ok(Outcome::Done)
}
