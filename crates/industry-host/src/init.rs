//! `industry init` (spec, "init"): the preflight, the answers, the machine
//! phase, the settings phase, then the units started and checked. A second
//! run finds everything done and changes nothing.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use settings::Settings;

use super::HostRunner;
use super::check;
use super::creds;
use super::machine;
use super::preflight;
use super::prompt::Prompt;
use super::release;
use super::settings_phase::{self, Needs};
use super::units_mark::Mark;
use provision::create::{Runner, Step, run_steps};
use provision::layout::Answers;
use provision::layout::Layout;
use service_containers::names;
use service_containers::workshop::{TURN, in_turn};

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

/// Takes `mark` aside before the units are restarted: a mark that another run
/// makes from then on is a file of its own, and stays for the next init. The
/// files to remove once the units are restarted, none where there is no mark.
/// Those of an init that did not get to its end are among them, by their whole
/// name, so that no other file counts as one.
fn take(mark: &Path) -> Result<Vec<PathBuf>, Stop> {
    let failed = |e: std::io::Error| Stop::Failed(format!("{}: {e}", mark.display()));
    let word = format!("{}.taken-", mark.display());
    let id = settings::secrets::random_id().map_err(Stop::Failed)?;
    match std::fs::rename(mark, format!("{word}{id}")) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        done => done.map_err(failed)?,
    }
    let mut taken = Vec::new();
    for entry in std::fs::read_dir(mark.with_file_name("")).map_err(failed)? {
        let path = entry.map_err(failed)?.path();
        let name = path.display().to_string();
        let of_an_init = name
            .strip_prefix(&word)
            .is_some_and(|w| w.len() == id.len() && w.bytes().all(|b| b.is_ascii_hexdigit()));
        if of_an_init {
            taken.push(path);
        }
    }
    Ok(taken)
}

/// Removes a mark, which may be gone already.
fn remove(mark: &Path) -> Result<(), Stop> {
    match std::fs::remove_file(mark) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        done => done.map_err(|e| Stop::Failed(format!("{}: {e}", mark.display()))),
    }
}

fn millwright_factories(s: &Settings) -> Option<Vec<String>> {
    s.millwright
        .as_ref()
        .map(|m| m.factories.keys().cloned().collect())
}

/// The pinned adapter files in the folder of their own tag, and then the
/// `tehas` command, which is read through the child host that folder holds:
/// on a new host, and where the pin moved, nothing stands there before
/// this. Files that are not the pin's stop the run; a command that cannot
/// be had is said and stops nothing. The pin it stood, for the hosts.
fn stand_tehas<R: HostRunner>(
    r: &R,
    l: &Layout,
    own_tag: Option<&str>,
    say: &mut impl FnMut(&str),
) -> Result<crate::adapter::Pin, Stop> {
    let pin = r.adapter_pin().map_err(Stop::Failed)?;
    if crate::adapter::place_program(l, &pin, None, own_tag, say).map_err(Stop::Failed)? {
        let stale = crate::adapter::hosts_stale(l);
        std::fs::write(&stale, "")
            .map_err(|e| Stop::Failed(format!("{}: {e}", stale.display())))?;
    }
    crate::adapter::open_program_folders(l, &pin).map_err(Stop::Failed)?;
    // The gateway goes through this folder to the rows file.
    if let Some(etc) = l.answers().parent() {
        provision::layout::open_to(l, etc, provision::layout::USER).map_err(Stop::Failed)?;
    }
    match r.tehas_command(l) {
        Ok(Some(m)) => say(&m),
        Ok(None) => {}
        Err(e) => say(&e),
    }
    Ok(pin)
}

/// The adapter hosts, as `init` stands them up: the users, the
/// certificates, the rows file and the units, then systemd's word on each
/// row after it has read the units. A row that fails is said and does not
/// stop the others; the run then stops with the failures, so it exits 1
/// with the other rows left standing. True when anything changed.
fn adapter_plan<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    settings_url: &str,
    pin: &crate::adapter::Pin,
    own_tag: Option<&str>,
    say: &mut impl FnMut(&str),
) -> Result<crate::adapter::Sync, Stop> {
    let repo = crate::adapter::settings_repo(settings_url).map_err(Stop::Settings)?;
    let entry = provision::releases::vetted_entry().map_err(Stop::Failed)?;
    let named = settings::view::Named {
        settings: &repo,
        backlog: None,
        components: &[],
        code_host: entry.git_root.as_deref(),
    };
    // Rows that do not read are the settings' own fault, answered with 78
    // like every other settings error; a row that fails to stand is 1.
    settings::view::rows(s, settings::view::Place::Host, &named).map_err(Stop::Settings)?;
    crate::adapter::sync(r, l, s, &named, pin, own_tag, say).map_err(Stop::Failed)
}

/// systemd's word on each row, after it has read the units. A row that
/// fails is said and does not stop the others; the run then stops with the
/// failures, so it exits 1 with the other rows left standing.
fn adapter_speak<R: Runner>(
    r: &R,
    l: &Layout,
    out: &mut crate::adapter::Sync,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    crate::adapter::sync_start(r, out, say);
    let stale = crate::adapter::hosts_stale(l);
    if stale.exists() {
        std::fs::remove_file(&stale)
            .map_err(|e| Stop::Failed(format!("{}: {e}", stale.display())))?;
    }
    for f in &out.failures {
        say(f);
    }
    if !out.failures.is_empty() {
        return Err(Stop::Failed(out.failures.join("\n")));
    }
    Ok(())
}

/// One `daemon-reload`, the words systemd reads the units with.
fn reload(r: &impl Runner, say: &mut impl FnMut(&str)) -> Result<(), Stop> {
    let words = argv_owners::systemd_argv_no_unit("daemon-reload", &[]);
    run_steps(
        r,
        &[Step::new(
            "systemd: read the units",
            words[0],
            strs(&words[1..]),
        )],
        say,
    )
    .map_err(Stop::Failed)
}

/// `init --units-only`: the units written from this program and the current
/// settings, read by systemd only when one changed. After every pull, so a
/// change to `[millwright] factories` reaches its unit's credential lines.
/// Settings that do not load stop it before any unit is written: a unit
/// written from them could drop millwright's lines it still needs. So does
/// a release whose program list cannot be read, the list the removal of a
/// left-behind program is decided from. systemd reads them too where a run
/// before ended with its mark standing. True when a unit changed.
pub fn units_only<R: HostRunner>(
    r: &R,
    l: &Layout,
    own_tag: Option<&str>,
    say: &mut impl FnMut(&str),
) -> Result<bool, Stop> {
    let a = provision::layout::load(l)
        .map_err(Stop::Settings)?
        .ok_or_else(|| Stop::Settings("no answers yet: run sudo industry init".to_owned()))?;
    let dir = settings_phase::settings_dir(l, &a);
    let loaded = settings_phase::load(l, &dir).map_err(Stop::Settings)?;
    let millwright = millwright_factories(&loaded.settings);
    let listed = release::host_programs().map_err(Stop::Failed)?;
    // Each factory that never had one gets a record of how it is read, which is
    // as before. This is what an upgrade runs of this release first. What goes
    // wrong stops the reads of that factory, and not its units.
    let names = loaded.settings.factories.keys().map(String::as_str);
    for why in service_containers::first_records(l, names) {
        say(&why);
    }
    // The mark of a run that ended early: systemd may not have read its units.
    let mark = Mark::new(l);
    let stood = mark.now();
    let unread = stood.as_deref().is_some_and(Mark::is_unread);
    // Without a mark the units are written all the same: this runs in every
    // upgrade and pull, and only one that is cut has a use for it.
    let mut marked = || {
        mark.make_beside().unwrap_or_else(|e| say(&e));
        Ok(())
    };
    let mut changed =
        machine::write_units(l, &dir, millwright.as_deref(), &mut marked).map_err(Stop::Failed)?;
    part_link(l, say);
    take_away_left_behind(l, &listed, say);
    let pin = stand_tehas(r, l, own_tag, say)?;
    // The adapter's units stand with the rest: the plan first, systemd's
    // word only after it has read the units, once for both parts.
    let mut hosts = adapter_plan(r, l, &loaded.settings, &a.settings_url, &pin, own_tag, say)?;
    changed |= hosts.changed;
    if changed || unread {
        reload(r, say)?;
        // Who changes units by this alone restarts what needs it, as an
        // upgrade does.
        mark.units_read(stood.as_deref())
            .unwrap_or_else(|e| say(&e));
    }
    pass_on(r, l, say);
    adapter_speak(r, l, &mut hosts, say)?;
    // With a workshop its `create` writes the names. The run that upgrades to
    // this release is the earlier one's program, and this is all that it starts
    // of this release on a host without.
    if let (Some(domain), None) = (&a.names, &loaded.settings.workshop)
        && names::to_write_again(l)
    {
        in_turn(l, "init", TURN, say)
            .and_then(|held| names::write(r, l, &held, domain, &loaded, say))
            .map_err(of_the_names)?;
    }
    Ok(changed)
}

/// Starts the timer of the pass over the factories' reads where one is read over
/// HTTPS and it is off: a way back that failed at its beginning took it out, and
/// a record that nobody compares stops its readers after three days. What fails is
/// said, and the units are written all the same.
fn pass_on<R: HostRunner>(r: &R, l: &Layout, say: &mut impl FnMut(&str)) {
    if service_containers::over_https(l).is_empty() {
        return;
    }
    let timer = provision::layout::READ_PASS[0];
    run_steps(r, &[turned_on(timer)], say)
        .unwrap_or_else(|e| say(&format!("{e}; the factories' reads are not looked after")));
}

/// `unit` enabled and started, where it is not both already.
fn turned_on(unit: &'static str) -> Step {
    let on = argv_owners::systemd_argv("enable", &["--now"], unit);
    // Enabled is not enough: a unit that stopped is started again.
    let is_on =
        format!("systemctl is-enabled --quiet {unit} && systemctl is-active --quiet {unit}");
    Step::new(&format!("start {unit}"), on[0], strs(&on[1..])).unless_cmd("sh", &["-c", &is_on])
}

fn of_the_names(stop: service_containers::workshop::Stop) -> Stop {
    match stop {
        service_containers::workshop::Stop::Settings(e) => Stop::Settings(e),
        service_containers::workshop::Stop::Failed(e) => Stop::Failed(e),
    }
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

pub fn run<R: HostRunner, P: Prompt>(
    r: &R,
    l: &Layout,
    own_tag: Option<&str>,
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
    // A run that ended before its restarts left its mark.
    let mut changed = l.units_stale().exists();
    let mark = Mark::new(l);
    let mut marked = || mark.make();
    changed |= machine::write_fix_files(l, &report.fixes, &mut marked).map_err(Stop::Failed)?;
    changed |= machine::write_units(l, &dir, None, &mut marked).map_err(Stop::Failed)?;
    part_link(l, say);
    machine::run(r, &machine::steps(l, &report, changed), say).map_err(Stop::Failed)?;
    // Once the accounts are made, since the child host runs as industry's
    // own, and before the settings, since the run may end there waiting for
    // a person: the command is on the host then too.
    let pin = stand_tehas(r, l, own_tag, say)?;

    let needs = settings_phase::run(r, l, &a, &facts, p, say).map_err(Stop::Settings)?;
    if needs.deploy_key.is_some() {
        return Ok(Outcome::Waiting(needs));
    }
    let loaded = settings_phase::load(l, &dir).map_err(Stop::Settings)?;
    let s = &loaded.settings;
    let millwright = millwright_factories(s);
    if millwright.is_some()
        && machine::write_units(l, &dir, millwright.as_deref(), &mut marked)
            .map_err(Stop::Failed)?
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
    let mut unnamed = false;
    if let Some(domain) = &a.names {
        // A `workshop create` at work may be handing the people's address over,
        // and the names go by who has it. This waits for its end, as the rest of
        // the host is to be set up all the same.
        in_turn(l, "init", TURN, say)
            .map_err(|e| match e {
                service_containers::workshop::Stop::Failed(why) => {
                    service_containers::workshop::Stop::Failed(format!(
                        "{why}. This init did not start the host's units: sudo industry init, \
                         run again, does"
                    ))
                }
                settings => settings,
            })
            .and_then(|held| match super::sockets::names_refused(r, l, s) {
                // The host's units start all the same: the command that hands
                // the workshop its sockets goes through the gateway.
                Some(why) => {
                    say(&why);
                    unnamed = true;
                    Ok(false)
                }
                None => names::write(r, l, &held, domain, &loaded, say),
            })
            .map_err(of_the_names)?;
    } else if !s.developers.is_empty() {
        say(
            "the settings name developers, but with no answer `names` the gateway has no name on the tailnet for them",
        );
    }

    // The adapter hosts stand before the check opens their sockets.
    let mut hosts = adapter_plan(r, l, s, &a.settings_url, &pin, own_tag, say)?;
    if hosts.changed {
        reload(r, say)?;
    }
    adapter_speak(r, l, &mut hosts, say)?;

    let new_keys = take(&l.gateway_stale())?;
    let loop_new = take(&l.loop_stale())?;
    let new_units = take(&l.units_stale())?;
    changed |= !new_units.is_empty();
    // The units that read the shared layer, the loop among them.
    let shared = creds::readers(&creds::layer(None));
    let mut start = Vec::new();
    for u in check::started(l, s) {
        start.push(turned_on(u));
        if changed {
            let again = argv_owners::systemd_argv("try-restart", &[], u);
            start.push(Step::new(
                &format!("restart {u} for its new unit"),
                again[0],
                strs(&again[1..]),
            ));
        } else if (!new_keys.is_empty() && shared.contains(&u))
            || (!loop_new.is_empty() && u == LOOP)
        {
            let again = argv_owners::systemd_argv("try-restart", &[], u);
            start.push(Step::new(
                &format!("restart {u} for its new keys or program"),
                again[0],
                strs(&again[1..]),
            ));
        }
    }
    run_steps(r, &start, say).map_err(Stop::Failed)?;
    // Another init that restarted the units too may have taken one away.
    for path in new_keys.iter().chain(&loop_new).chain(&new_units) {
        remove(path)?;
    }
    check::run(r, l, s, say).map_err(|lines| Stop::Failed(lines.join("\n")))?;

    for name in s.factories.keys() {
        if check::found(r, name) == Ok(check::Found::Missing) {
            say(&format!("next: sudo industry factory create {name}"));
        }
    }
    if unnamed {
        return Err(Stop::Failed(
            "all but Caddy's names is done: what is said of the workshop above comes first"
                .to_owned(),
        ));
    }
    Ok(Outcome::Done)
}
