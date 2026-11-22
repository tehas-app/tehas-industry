//! The host's commands: `init`, `doctor`, `secrets`, `settings check`, and
//! the factory commands run through the host's credentials. `main.rs` hands
//! them here first.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use super::bootstrap;
use super::check;
use super::creds;
use super::github_setup::{self, RealClock};
use super::init::{self, Outcome, Stop};
use super::preflight;
use super::prompt::{Never, Terminal};
use super::release;
use super::settings_phase::{self, Needs};
use super::skill_repos;
use super::upgrade;
use provision::create::{Runner, System, run_steps};
use provision::layout::answers;
use provision::layout::{Layout, USER};

pub const USAGE: &str = "       industry init [--preseed FILE] | --dump | --units-only
       industry bootstrap USER@HOST [--preseed FILE] [--version vX.Y.Z]
       industry doctor
       industry upgrade [--version vX.Y.Z] [--force]
       industry secrets set NAME [--factory PROJECT]   (the value on stdin)
       industry secrets unset NAME... [--factory PROJECT]
       industry secrets list [--factory PROJECT]
       industry developer key NAME
       industry github setup [--existing --app-id N --app-key-file P] [--owner O] [--name N] [--factory F]
       industry github check [--factory F]
       industry settings check --repo DIR [--secrets DIR]
       industry version
       industry fleet unlock [--force] INDUSTRY | status INDUSTRY

  init            set this host up, or bring it up to date: Incus, the
                  industry user, the settings checkout, the secrets, the
                  units, then a check. Asks what it needs; with --preseed
                  it asks nothing and says what it waits for. Safe to run
                  again. --dump prints the answers it keeps. --units-only
                  writes only the units, from the current settings, and
                  has systemd read them when one changed
  bootstrap       from a laptop with gh signed in: download the release
                  for the host, check its signature, copy it over ssh and
                  run init there, asking here
  doctor          the preflight and the check, and each factory's
                  machine against its size, changing nothing
  upgrade         move this host's programs and the workshop's skills to a
                  release: checked, kept as .prev, and put back when the
                  check fails. Then, when the workshop's container is there,
                  workshop create gives it the new ones and restarts
                  the workshop. Factories and the concierge's container are
                  not touched: concierge create after it gives the
                  concierge the new ones
  secrets         set one secret, remove some, or list the names of a
                  layer. unset takes several names, writes the layer once
                  and restarts its readers once; it refuses them all when
                  one is not a name or the layer does not set it
  github setup    make the industry's one GitHub App from a manifest (one
                  link to open, one code to paste back), or take one with
                  --existing; its key, client ID and secret go into
                  industry.env. Prints the [github] lines for industry.toml.
                  On a host that has its app it only checks. --factory
                  makes or takes an app of that factory alone: its key goes
                  into <factory>.env, and it prints the [github] lines for
                  the factory's factory.toml
  github check    the app's login and permissions, one token made, and
                  whether it reaches every repository the settings name;
                  then each factory with an app of its own, on its own
                  repositories. --factory checks that factory's app alone
  developer key   a new gateway key for a [[developer]] of the settings,
                  printed once on stdout; the old one stops working
  settings check  load the settings as the loop would, and say what is wrong;
                  a factory whose tag is older than the lowest tehas
                  release industry supports is refused, and so is an
                  instance.env that leaves out a setting the rules of the
                  pulled tehas release require. Each value is checked by
                  the factory's own release at factory create. The
                  secrets are checked too: each line of industry.env and of
                  each factory's <project>.env must be one the secrets
                  file's grammar takes, in --secrets DIR, or as root on a
                  host init set up, in the host's encrypted secrets. Every
                  problem is listed, and any exits 78
  version         the release this program is, as vX.Y.Z
  fleet           industry-fleet's host side, run as industry: unlock voids
                  the rollout's ticket so a running rollout stops before its
                  next step, never killed; --force also clears the lock a
                  run that died left. status says what holds the industry.
                  It touches the fleet state directory and nothing else
  On a host init set up, run as root without --repo, the factory commands
  run as industry with that factory's secrets, workshop create, wizard
  create and obeya create as root with millwright's, and concierge create as
  industry with the shared secrets";

fn say(line: &str) {
    // The GitHub wizard's link is pasted into a browser whole: no prefix.
    if line.starts_with("data:text/html;base64,") {
        eprintln!("{line}");
    } else {
        eprintln!("industry: {line}");
    }
}

/// Whether `/proc/self/status` says the process is root.
pub fn is_root(status: &str) -> bool {
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|u| u.split_whitespace().nth(1))
        == Some("0")
}

fn root() -> Result<(), ExitCode> {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    if is_root(&status) {
        Ok(())
    } else {
        say("run it with sudo");
        // 77: no permission, as sysexits has it.
        Err(ExitCode::from(77))
    }
}

/// `systemd-run`'s arguments for a factory command as the industry user,
/// with the shared layer and the factory's own. `rest` is the command after
/// `factory`, its project second.
pub fn elevate(l: &Layout, settings: &Path, rest: &[String]) -> Vec<String> {
    let mut a: Vec<String> = [
        "--pipe",
        "--wait",
        "--collect",
        "--quiet",
        &format!("--uid={USER}"),
        "-p",
        "SupplementaryGroups=incus-admin",
        "-p",
        &format!("LoadCredentialEncrypted={}", creds::layer(None)),
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    if let Some(project) = rest.get(1) {
        a.push("-p".to_owned());
        a.push(format!(
            "LoadCredentialEncrypted={}",
            creds::layer(Some(project))
        ));
    }
    a.push("--".to_owned());
    a.push(l.bin().join("industry").display().to_string());
    a.push("factory".to_owned());
    a.extend_from_slice(rest);
    a.push("--repo".to_owned());
    a.push(settings.display().to_string());
    a
}

/// `systemd-run`'s arguments for `workshop create` as root, with the shared
/// layer and, when the host has one, millwright's: the workshop shares
/// millwright's gateway key. Root, not industry: it writes the gate's
/// sudoers rule and the gate user's key, which only root may change.
/// industry is in incus-admin, root on the host, so this gives nothing
/// away.
pub fn elevate_workshop(l: &Layout, settings: &Path, millwright_layer: bool) -> Vec<String> {
    elevate_root(l, settings, millwright_layer, "workshop")
}

/// `systemd-run`'s arguments for `wizard create`, as `workshop create`'s: the
/// wizard's keys are millwright's and the workshop's, and it writes Caddy's names,
/// which are root's.
pub fn elevate_wizard(l: &Layout, settings: &Path, millwright_layer: bool) -> Vec<String> {
    elevate_root(l, settings, millwright_layer, "wizard")
}

/// `systemd-run`'s arguments for `obeya create`, as `wizard create`'s: Obeya
/// shares millwright's gateway key, and it writes Caddy's names, which are
/// root's.
pub fn elevate_obeya(l: &Layout, settings: &Path, millwright_layer: bool) -> Vec<String> {
    elevate_root(l, settings, millwright_layer, "obeya")
}

fn elevate_root(l: &Layout, settings: &Path, millwright_layer: bool, command: &str) -> Vec<String> {
    let mut a: Vec<String> = [
        "--pipe",
        "--wait",
        "--collect",
        "--quiet",
        "--uid=root",
        "-p",
        &format!("LoadCredentialEncrypted={}", creds::layer(None)),
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    if millwright_layer {
        a.push("-p".to_owned());
        a.push(format!(
            "LoadCredentialEncrypted={}",
            creds::layer(Some(settings::MILLWRIGHT))
        ));
    }
    a.push("--".to_owned());
    a.push(l.bin().join("industry").display().to_string());
    a.extend([command.to_owned(), "create".to_owned(), "--repo".to_owned()]);
    a.push(settings.display().to_string());
    a
}

/// `systemd-run`'s arguments for `concierge create` as the industry user,
/// with the shared layer, where init puts the concierge's keys. Unlike `workshop
/// create` it changes nothing that is root's on the host.
pub fn elevate_concierge(l: &Layout, settings: &Path) -> Vec<String> {
    let mut a: Vec<String> = [
        "--pipe",
        "--wait",
        "--collect",
        "--quiet",
        &format!("--uid={USER}"),
        "-p",
        "SupplementaryGroups=incus-admin",
        "-p",
        &format!("LoadCredentialEncrypted={}", creds::layer(None)),
        "--",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    a.push(l.bin().join("industry").display().to_string());
    a.extend([
        "concierge".to_owned(),
        "create".to_owned(),
        "--repo".to_owned(),
    ]);
    a.push(settings.display().to_string());
    a
}

/// `workshop create` on a host init set up: run as root, without `--repo`.
fn workshop(rest: &[String]) -> Option<ExitCode> {
    as_root(rest, elevate_workshop)
}

/// `wizard create` on a host init set up: run as root, without `--repo`.
fn wizard(rest: &[String]) -> Option<ExitCode> {
    as_root(rest, elevate_wizard)
}

/// `obeya create` on a host init set up: run as root, without `--repo`.
fn obeya(rest: &[String]) -> Option<ExitCode> {
    as_root(rest, elevate_obeya)
}

fn as_root(rest: &[String], elevate: fn(&Layout, &Path, bool) -> Vec<String>) -> Option<ExitCode> {
    if rest != ["create"] {
        return None;
    }
    let l = Layout::system();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let a = answers::load(&l).ok().flatten()?;
    if !is_root(&status) {
        return None;
    }
    let dir = settings_phase::settings_dir(&l, &a);
    let layer = l
        .credstore()
        .join(creds::layer(Some(settings::MILLWRIGHT)))
        .is_file();
    let ran = std::process::Command::new("systemd-run")
        .args(elevate(&l, &dir, layer))
        .status();
    Some(match ran {
        Ok(s) => ExitCode::from(u8::try_from(s.code().unwrap_or(1)).unwrap_or(1)),
        Err(e) => {
            say(&format!("systemd-run: {e}"));
            ExitCode::from(1)
        }
    })
}

/// `concierge create` on a host init set up: run as root, without `--repo`.
fn concierge(rest: &[String]) -> Option<ExitCode> {
    if rest != ["create"] {
        return None;
    }
    let l = Layout::system();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let a = answers::load(&l).ok().flatten()?;
    if !is_root(&status) {
        return None;
    }
    let dir = settings_phase::settings_dir(&l, &a);
    let ran = std::process::Command::new("systemd-run")
        .args(elevate_concierge(&l, &dir))
        .status();
    Some(match ran {
        Ok(s) => ExitCode::from(u8::try_from(s.code().unwrap_or(1)).unwrap_or(1)),
        Err(e) => {
            say(&format!("systemd-run: {e}"));
            ExitCode::from(1)
        }
    })
}

/// The factory commands a host's `industry factory …` may run: the names
/// `main.rs` parses, taken from the one list in [`industry::ops`](crate::ops)
/// so the two cannot drift apart. A name added to `Op` is the host's name
/// too; a hand-kept array here would be a command the host refused and no
/// test noticed.
pub fn factory_ops() -> [&'static str; 9] {
    crate::ops::Op::NAMES
}

fn code(c: u8) -> Option<ExitCode> {
    Some(ExitCode::from(c))
}

fn waiting(needs: &Needs) {
    if let Some(key) = &needs.deploy_key {
        say("waiting for the deploy key to be added to the settings repository, read-only:");
        say(&format!("  {key}"));
    }
    for name in &needs.secrets {
        say(&format!(
            "waiting for {name}: printf '%s' \"$VALUE\" | sudo industry secrets set {name}"
        ));
    }
    if needs.github {
        say("waiting for the industry's GitHub App: sudo industry github setup");
    }
    if !needs.nothing() {
        say("then run sudo industry init again");
    }
}

fn init(args: &[String]) -> Option<ExitCode> {
    let l = Layout::system();
    let (mut preseed, mut dump, mut units_only) = (None, false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--preseed" => preseed = Some(PathBuf::from(it.next()?)),
            "--dump" => dump = true,
            "--units-only" => units_only = true,
            _ => return None,
        }
    }
    if dump {
        return match answers::load(&l) {
            Ok(Some(a)) => {
                print!("{}", a.to_toml());
                code(0)
            }
            Ok(None) => {
                say("no answers yet: run sudo industry init");
                code(78)
            }
            Err(e) => {
                say(&e);
                code(78)
            }
        };
    }
    if let Err(c) = root() {
        return Some(c);
    }
    if units_only {
        return Some(units(&l));
    }
    let r = System;
    let done = match preseed {
        Some(path) => {
            let a = match std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|t| answers::parse(&t))
            {
                Ok(a) => a,
                Err(e) => {
                    say(&format!("{}: {e}", path.display()));
                    return code(78);
                }
            };
            init::run(&r, &l, Some(a), &mut Never, &mut say)
        }
        None => init::run(&r, &l, None, &mut Terminal, &mut say),
    };
    match done {
        Ok(Outcome::Done) => {
            say("this host is set up");
            skills_waiting(&l);
            code(0)
        }
        Ok(Outcome::Waiting(needs)) => {
            waiting(&needs);
            code(0)
        }
        Err(Stop::Settings(e)) => {
            e.lines().for_each(say);
            code(78)
        }
        Err(Stop::Failed(e)) => {
            e.lines().for_each(say);
            code(1)
        }
    }
}

/// Says so when the settings name skills repositories the host does not
/// have in place: `bootstrap` installs the release's skills before the host
/// has its settings, and `upgrade` is what fetches the others.
fn skills_waiting(l: &Layout) {
    let Ok(Some(a)) = answers::load(l) else {
        return;
    };
    let Ok(s) = settings_phase::load(&settings_phase::settings_dir(l, &a)) else {
        return;
    };
    if skill_repos::pending(&s.skills, &skill_repos::installed(&l.skills())) {
        say("the skills repositories of the settings are not in place: \
             sudo industry upgrade fetches them and puts them there");
    }
}

/// The units from this program and the current settings, for `upgrade` and
/// after every pull.
fn units(l: &Layout) -> ExitCode {
    match init::units_only(&System, l, &mut say) {
        Ok(_) => ExitCode::SUCCESS,
        Err(Stop::Settings(e)) => {
            e.lines().for_each(say);
            ExitCode::from(78)
        }
        Err(Stop::Failed(e)) => {
            e.lines().for_each(say);
            ExitCode::from(1)
        }
    }
}

fn doctor() -> ExitCode {
    let l = Layout::system();
    let r = System;
    let facts = match preflight::gather(&r) {
        Ok(f) => f,
        Err(e) => {
            say(&e);
            return ExitCode::from(78);
        }
    };
    let mut bad = preflight::check(&facts, None).problems;
    match answers::load(&l) {
        Ok(Some(a)) => match settings_phase::load(&settings_phase::settings_dir(&l, &a)) {
            Ok(s) => {
                if let Ok(b) = settings::bridge::bridge(&s) {
                    bad.extend(preflight::clashes(&facts, b));
                }
                if let Err(lines) = check::doctor(&r, &l, &s, &mut say) {
                    bad.extend(lines);
                }
                bad.extend(check::sizes(&r, &s, &mut say));
            }
            Err(e) => bad.push(e),
        },
        Ok(None) => bad.push("init has not run on this host".to_owned()),
        Err(e) => bad.push(e),
    }
    if bad.is_empty() {
        say("all is well");
        ExitCode::SUCCESS
    } else {
        bad.iter().for_each(|b| say(b));
        ExitCode::from(1)
    }
}

fn secrets(args: &[String]) -> Option<ExitCode> {
    let (sub, rest) = args.split_first()?;
    let (mut name, mut factory) = (None, None);
    let mut unset_names: Vec<String> = Vec::new();
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--factory" => factory = Some(it.next()?.clone()),
            n if sub == "unset" => unset_names.push(n.to_owned()),
            n if name.is_none() && sub == "set" => name = Some(n.to_owned()),
            _ => return None,
        }
    }
    if sub == "unset" && unset_names.is_empty() {
        return None;
    }
    if let Err(c) = root() {
        return Some(c);
    }
    let (l, r) = (Layout::system(), System);
    match sub.as_str() {
        "set" => {
            let name = name?;
            let mut value = String::new();
            if let Err(e) = std::io::stdin().read_to_string(&mut value) {
                say(&e.to_string());
                return code(1);
            }
            let value = value.strip_suffix('\n').unwrap_or(&value);
            match creds::set(&r, &l, factory.as_deref(), &name, value, &mut say) {
                Ok(()) => code(0),
                Err(e) => {
                    say(&e);
                    code(1)
                }
            }
        }
        "unset" => {
            let names: Vec<&str> = unset_names.iter().map(String::as_str).collect();
            match creds::unset(&r, &l, factory.as_deref(), &names, &mut say) {
                Ok(()) => code(0),
                Err(e) => {
                    say(&e);
                    code(1)
                }
            }
        }
        "list" => match creds::read(&r, &l, &creds::layer(factory.as_deref())) {
            Ok(text) => {
                creds::names(&text).iter().for_each(|n| println!("{n}"));
                code(0)
            }
            Err(e) => {
                say(&e);
                code(1)
            }
        },
        _ => None,
    }
}

/// `industry github setup …` and `industry github check`.
fn github(args: &[String]) -> Option<ExitCode> {
    let (sub, rest) = args.split_first()?;
    let mut o = github_setup::Options::default();
    let (mut existing, mut id, mut key) = (false, None, None);
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--factory" => o.factory = Some(it.next()?.clone()),
            _ if sub != "setup" => return None,
            "--existing" => existing = true,
            "--app-id" => id = Some(it.next()?.parse::<u64>().ok()?),
            "--app-key-file" => key = Some(PathBuf::from(it.next()?)),
            "--owner" => o.owner = Some(it.next()?.clone()),
            "--name" => o.name = Some(it.next()?.clone()),
            _ => return None,
        }
    }
    match (existing, id, key) {
        (true, Some(id), Some(key)) => o.existing = Some((id, key)),
        (false, None, None) => {}
        _ => return None,
    }
    if sub != "setup" && sub != "check" {
        return None;
    }
    if let Err(c) = root() {
        return Some(c);
    }
    let (l, r) = (Layout::system(), System);
    let a = match answers::load(&l) {
        Ok(Some(a)) => a,
        Ok(None) => {
            say("init has not run on this host");
            return code(78);
        }
        Err(e) => {
            say(&e);
            return code(78);
        }
    };
    let dir = settings_phase::settings_dir(&l, &a);
    let s = match settings_phase::load(&dir) {
        Ok(s) => s,
        Err(e) => {
            e.lines().for_each(say);
            return code(78);
        }
    };
    let secrets = match creds::read(&r, &l, &creds::layer(None)) {
        Ok(t) => t,
        Err(e) => {
            say(&e);
            return code(1);
        }
    };
    settings::obsolete(&s, &secrets).iter().for_each(|w| say(w));
    let refused = settings::refused_secrets(&secrets);
    if !refused.is_empty() {
        refused.iter().for_each(|e| say(e));
        return code(78);
    }
    if sub == "check" {
        let industry = match &o.factory {
            Some(_) => None,
            None => Some(github_setup::check(&r, &s, &dir, &a.settings_url, &secrets)),
        };
        // Each factory with an app of its own, or the one --factory names.
        let own: Vec<&String> = match &o.factory {
            Some(name) => vec![name],
            None => s
                .factories
                .iter()
                .filter(|(_, f)| f.app.is_some())
                .map(|(n, _)| n)
                .collect(),
        };
        let mut reports = industry.into_iter().collect::<Vec<_>>();
        for name in own {
            reports.push(
                creds::read(&r, &l, &creds::layer(Some(name)))
                    .and_then(|t| github_setup::check_factory(&r, &s, &dir, name, &t)),
            );
        }
        let mut status = 0;
        for report in reports {
            match report {
                Ok(report) => {
                    report.lines.iter().for_each(|l| say(l));
                    if !report.ok() && status == 0 {
                        status = 1;
                    }
                }
                Err(e) => {
                    say(&e);
                    status = 78;
                }
            }
        }
        return code(status);
    }
    let done = github_setup::setup(
        &r,
        &l,
        &s,
        &dir,
        &a.settings_url,
        &o,
        &mut Terminal,
        &mut RealClock,
        &mut say,
    );
    match done {
        Ok(_) => code(0),
        Err(github_setup::Stop::NoOne(e)) => {
            say(&e);
            code(78)
        }
        Err(github_setup::Stop::Failed(e)) => {
            e.lines().for_each(say);
            code(1)
        }
    }
}

fn developer(args: &[String]) -> Option<ExitCode> {
    let [sub, name] = args else { return None };
    if sub != "key" {
        return None;
    }
    if let Err(c) = root() {
        return Some(c);
    }
    let (l, r) = (Layout::system(), System);
    let s = match answers::load(&l) {
        Ok(Some(a)) => settings_phase::load(&settings_phase::settings_dir(&l, &a)),
        Ok(None) => Err("init has not run on this host".to_owned()),
        Err(e) => Err(e),
    };
    let s = match s {
        Ok(s) => s,
        Err(e) => {
            e.lines().for_each(say);
            return code(78);
        }
    };
    match creds::developer_key(&r, &l, &s.developers, name, &mut say) {
        Ok(key) => {
            println!("{key}");
            code(0)
        }
        Err(e) => {
            say(&e);
            code(1)
        }
    }
}

/// `industry settings check --repo <dir> [--secrets <dir>]`: the settings
/// after `industry upgrade`'s rewrite, judged on a copy. A 1.0.x release
/// upgrading to this one asks it, so a tree that still holds a key the
/// rewrite takes out passes.
fn check_settings(args: &[String]) -> Option<ExitCode> {
    let (mut dir, mut secrets) = (None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--repo" if dir.is_none() => dir = Some(PathBuf::from(it.next()?)),
            "--secrets" if secrets.is_none() => secrets = Some(PathBuf::from(it.next()?)),
            _ => return None,
        }
    }
    let given = dir?;
    // A 1.0.x tree is judged as the upgrade leaves it: rewritten, on a copy,
    // so the check never writes the settings it is given.
    let scratch =
        std::env::temp_dir().join(format!("industry-settings-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let checked = check_rewritten(&given, &scratch, secrets.as_deref());
    let _ = std::fs::remove_dir_all(&scratch);
    checked
}

fn check_rewritten(given: &Path, dir: &Path, secrets: Option<&Path>) -> Option<ExitCode> {
    match settings::rewritten_copy(given, dir) {
        Ok(changes) => changes
            .iter()
            .for_each(|c| say(&format!("industry upgrade rewrites {c}"))),
        Err(e) => {
            say(&e);
            return code(78);
        }
    }
    match settings::load(dir) {
        Ok(s) => {
            s.notes.iter().for_each(|n| say(n));
            let mut refused = provision::lifecycle::unsupported(&s);
            refused.extend(provision::lifecycle::unset_required(&s));
            refused.extend(match secrets {
                Some(secrets) => secrets_refused_in(&s, dir, secrets),
                None => host_secrets_refused(&s),
            });
            if !refused.is_empty() {
                refused.iter().for_each(|p| say(p));
                return code(78);
            }
            say("the settings are good");
            code(0)
        }
        Err(problems) => {
            problems.to_string().lines().for_each(say);
            code(78)
        }
    }
}

/// The layers the settings check reads: the shared one, millwright's and
/// the concierge's, and each factory's own.
fn checked_layers(s: &settings::Settings) -> Vec<String> {
    std::iter::once(creds::layer(None))
        .chain(creds::OWN_LAYERS.iter().map(|o| creds::layer(Some(*o))))
        .chain(s.factories.keys().map(|f| creds::layer(Some(f))))
        .collect()
}

/// What the settings check refuses of the tokens in a directory of them:
/// every problem of each of [`checked_layers`]. A directory that is not
/// there is one: the check cannot vouch for files it did not find.
fn secrets_refused_in(s: &settings::Settings, repo: &Path, secrets: &Path) -> Vec<String> {
    if !secrets.is_dir() {
        return vec![format!("{}: not a directory of secrets", secrets.display())];
    }
    checked_layers(s)
        .iter()
        .flat_map(|file| provision::create::refused_in(secrets, repo, file))
        .collect()
}

/// The same of the host's encrypted secrets, when this runs as root on a
/// host init set up; nothing anywhere else, where there are none to read.
/// A layer that cannot be read is said: the check cannot vouch for it.
fn host_secrets_refused(s: &settings::Settings) -> Vec<String> {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let l = Layout::system();
    if !is_root(&status) || !matches!(answers::load(&l), Ok(Some(_))) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for layer in checked_layers(s) {
        match creds::read(&System, &l, &layer) {
            Ok(text) => out.extend(
                settings::envfile::problems(&text)
                    .into_iter()
                    .chain(settings::refused_names(&text))
                    .map(|e| format!("{layer}: {e}")),
            ),
            Err(e) => out.push(e),
        }
    }
    out
}

/// A factory command on a host init set up: run as root, without `--repo`.
fn factory(rest: &[String]) -> Option<ExitCode> {
    if !factory_ops().contains(&rest.first()?.as_str()) || rest.iter().any(|a| a == "--repo") {
        return None;
    }
    let l = Layout::system();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let a = answers::load(&l).ok().flatten()?;
    if !is_root(&status) {
        return None;
    }
    let dir = settings_phase::settings_dir(&l, &a);
    // systemd-run starts the command afresh, so the person who asked is
    // passed on for a drain's or stop's hold note.
    let by = std::env::var("SUDO_USER")
        .or_else(|_| std::env::var("USER"))
        .ok();
    let mut args = vec![format!(
        "--setenv=INDUSTRY_BY={}",
        provision::hold::who(by.as_deref())
    )];
    args.extend(elevate(&l, &dir, rest));
    let ran = std::process::Command::new("systemd-run")
        .args(args)
        .status();
    Some(match ran {
        Ok(s) => ExitCode::from(u8::try_from(s.code().unwrap_or(1)).unwrap_or(1)),
        Err(e) => {
            say(&format!("systemd-run: {e}"));
            ExitCode::from(1)
        }
    })
}

fn bootstrap(args: &[String]) -> Option<ExitCode> {
    let (target, rest) = args.split_first()?;
    let (mut preseed, mut tag) = (None, format!("v{}", release::version()));
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--preseed" => preseed = Some(PathBuf::from(it.next()?)),
            "--version" => tag = it.next()?.clone(),
            _ => return None,
        }
    }
    Some(match bootstrap_run(target, &tag, preseed.as_deref()) {
        Ok(code) => code,
        Err(e) => {
            say(&e);
            ExitCode::from(1)
        }
    })
}

fn bootstrap_run(target: &str, tag: &str, preseed: Option<&Path>) -> Result<ExitCode, String> {
    let r = System;
    let uname = r
        .ask(
            "ssh",
            &[target.to_owned(), "uname".to_owned(), "-m".to_owned()],
        )
        .map_err(|e| e.to_string())?;
    if !uname.ok() {
        return Err(format!("ssh {target}: {}", uname.failure()));
    }
    let arch = provision::layout::release::arch(&String::from_utf8_lossy(&uname.stdout))?;
    let dir = std::env::temp_dir().join(format!("industry-bootstrap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let done = (|| {
        say(&format!("download {tag} for {arch}"));
        bootstrap::download(&r, tag, arch, &dir)?;
        let [tarball, _, sig] = provision::layout::release::files(tag, arch);
        let data = std::fs::read(dir.join(&tarball)).map_err(|e| e.to_string())?;
        let signature = std::fs::read_to_string(dir.join(&sig)).map_err(|e| e.to_string())?;
        release::verify(&data, &signature, tag, &tarball)?;
        say(&format!("{tarball}: the signature holds"));
        run_steps(
            &r,
            &bootstrap::install_steps(target, tag, arch, &dir, preseed)?,
            &mut say,
        )
    })();
    let _ = std::fs::remove_dir_all(&dir);
    done?;
    let status = std::process::Command::new("ssh")
        .args(bootstrap::init_command(
            target,
            preseed.map(|_| bootstrap::remote_preseed()),
        ))
        .status()
        .map_err(|e| format!("ssh: {e}"))?;
    Ok(ExitCode::from(
        u8::try_from(status.code().unwrap_or(1)).unwrap_or(1),
    ))
}

fn upgrade(args: &[String]) -> Option<ExitCode> {
    let (mut wanted, mut force) = (None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--version" => wanted = Some(it.next()?.clone()),
            "--force" => force = true,
            _ => return None,
        }
    }
    if let Err(c) = root() {
        return Some(c);
    }
    let verify = |dir: &Path, tag: &str, arch: &str| {
        let [tarball, _, sig] = provision::layout::release::files(tag, arch);
        let data = std::fs::read(dir.join(&tarball)).map_err(|e| e.to_string())?;
        let signature = std::fs::read_to_string(dir.join(&sig)).map_err(|e| e.to_string())?;
        release::verify(&data, &signature, tag, &tarball)
    };
    Some(
        match upgrade::run(
            &System,
            &Layout::system(),
            wanted.as_deref(),
            force,
            verify,
            &mut say,
        ) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                e.lines().for_each(say);
                ExitCode::from(1)
            }
        },
    )
}

/// `industry fleet ...`: only the forms `fleet::unlock::parse` takes, run
/// on the fleet state directory and nothing else. It needs no root: the
/// laptop runs it as industry, which owns that directory.
fn fleet_command(rest: &[String]) -> ExitCode {
    let form = match fleet::unlock::parse(rest) {
        Ok(f) => f,
        Err(e) => {
            e.lines().for_each(say);
            return ExitCode::from(fleet::unlock::USAGE);
        }
    };
    let now = net::now();
    match fleet::unlock::host(&provision::layout::Layout::system(), &form, now) {
        Ok((lines, code)) => {
            lines.iter().for_each(|l| println!("{l}"));
            ExitCode::from(code)
        }
        Err(e) => {
            say(&e);
            ExitCode::from(1)
        }
    }
}

/// The host's commands, or None for one `main.rs` parses itself.
pub fn main(args: &[String]) -> Option<ExitCode> {
    let (command, rest) = args.split_first()?;
    let done = match command.as_str() {
        "init" => init(rest),
        "bootstrap" => bootstrap(rest),
        "upgrade" => upgrade(rest),
        "doctor" if rest.is_empty() => {
            if let Err(c) = root() {
                return Some(c);
            }
            Some(doctor())
        }
        "secrets" => secrets(rest),
        "developer" => developer(rest),
        "github" => github(rest),
        "settings" if rest.first().map(String::as_str) == Some("check") => {
            check_settings(&rest[1..])
        }
        "factory" => return factory(rest),
        "workshop" => return workshop(rest),
        // The workshop's name before the rename. Every release it is upgraded
        // from knows the new name.
        "foreman" => {
            say(
                "foreman is the workshop's old name and is no longer known: run sudo industry workshop create",
            );
            return Some(ExitCode::from(78));
        }
        // The chat era's name. A host's upgrade from it runs this, and is
        // told the way on.
        "chat" => {
            say(&format!(
                "chat create is the chat era's name for workshop create, which this release \
                 no longer knows; {}",
                settings::CHAT_ERA_UPGRADE
            ));
            return Some(ExitCode::from(78));
        }
        "concierge" => return concierge(rest),
        "wizard" => return wizard(rest),
        "obeya" => return obeya(rest),
        "version" if rest.is_empty() => {
            println!("{}", release::tag());
            Some(ExitCode::SUCCESS)
        }
        "fleet" => return Some(fleet_command(rest)),
        _ => return None,
    };
    // A command of the host's with arguments it does not take.
    done.or_else(|| {
        eprintln!("usage:\n{USAGE}");
        Some(ExitCode::from(64))
    })
}
