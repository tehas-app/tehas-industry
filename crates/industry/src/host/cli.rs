//! The host's commands: `init`, `doctor`, `secrets`, `settings check`, and
//! the factory commands run through the host's credentials. `main.rs` hands
//! them here first.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::host::attended;
use crate::host::reads::{self, Reads};
use industry_host::creds::{self, elevate, elevate_annex, elevate_workshop};
use industry_host::init::{self, Outcome, Stop};
use industry_host::preflight;
use industry_host::upgrade;
use industry_host::{GithubOptions, GithubStop, On, RealClock};
use industry_host::{HostRunner, KeysBefore, Needs, Never, Terminal};
use provision::create::{OnProject, Runner, System, run_steps};
use provision::layout::Layout;
use provision::layout::Loaded;
use service_containers::workshop::{annexes_unreached, chats_refused};

pub const USAGE: &str = "       industry init [--preseed FILE] | --dump | --units-only
       industry bootstrap USER@HOST [--preseed FILE] [--version vX.Y.Z]
       industry doctor [--project NAME]
       industry upgrade [--version vX.Y.Z] [--force] [--project NAME]
       industry upgrade --continue vX.Y.Z [--project NAME]
       industry secrets set NAME [--factory PROJECT]   (the value on stdin)
       industry secrets unset NAME... [--factory PROJECT]
       industry secrets unset --line N [--factory PROJECT]
       industry secrets renew PROJECT
       industry secrets list [--factory PROJECT]
       industry developer key NAME
       industry github setup [--existing --app-id N --app-key-file P] [--owner O] [--name N] [--factory F]
       industry github check [--factory F]
       industry settings check --repo DIR [--secrets DIR]
       industry settings pull --checkout DIR --repo DIR --state DIR
       industry settings finish-pull --checkout DIR
       industry workshop lock
       industry read on NAME [--yes PIN] | first NAME | learn NAME [--yes PIN] | keys NAME | confirm
       industry read pass
       industry read leave
       industry version

  init            set this host up, or bring it up to date: Incus, the
                  industry user, the settings checkout, the secrets, the
                  units, then a check. Asks what it needs; with --preseed
                  it asks nothing and says what it waits for. Safe to run
                  again. --dump prints the answers it keeps. --units-only
                  writes only the units, from the current settings, and
                  has systemd read them when one changed; with names and
                  no workshop it also mends the log in Caddy's file
  bootstrap       from a laptop: download the release for the host, check
                  its signature, copy it over ssh and run init there,
                  asking here
  doctor          the preflight and the check, and each factory's
                  machine against its size, changing nothing
  upgrade         move this host's programs and the workshop's skills to a
                  release: checked, kept as .prev, and put back when the
                  check fails. Then, when the workshop's container is there,
                  workshop create gives it the new ones and restarts
                  the workshop. Factories are not touched. While a
                  container named concierge, the 1.x concierge's, is
                  here, it changes nothing and exits 78. When this
                  program cannot read the settings and the release's
                  check passes, the release's own program finishes it
                  with --continue and the version the host ran; that
                  entry is refused anywhere but the upgrade's work folder
  secrets         set one secret, remove some, or list the names of a
                  layer. unset takes several names, writes the layer once
                  and restarts its readers once; it refuses them all when
                  one is not a name or the layer does not set it. When the
                  layer sets none of them, it takes out the copies an
                  earlier unset left in the workshop's container. list
                  tells a line that is refused, or may be a value with no
                  name, by its number: unset --line takes that one out.
                  renew sets a new MCP key for one factory of the chat and
                  shows it nowhere: the factory has it from its next
                  upgrade, the chat from the next workshop create
  github setup    make the industry's one app for the adapter from a
                  manifest (one link to open, one code to paste back), or
                  take one with --existing; its key, client ID and secret
                  go into industry.env. Prints the [adapter] lines for
                  industry.toml. On a host that has its app it only checks.
                  --factory does it for an app of that factory alone, with
                  <factory>.env and the factory's factory.toml
  github check    the app's login and permissions, one token made, and
                  whether it reaches every repository the settings name;
                  then each factory with an adapter's app of its own, on its
                  own repositories. --factory checks that factory's app alone
  developer key   a new gateway key for a [[developer]] of the settings,
                  printed once on stdout; the old one stops working. Its
                  base address, and how to list its models, on stderr
  settings check  load the settings as the loop would, and say what is wrong;
                  each plugin's version is asked of its repository, and
                  run as root the check keeps what one confirmed;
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
  settings pull   what industry-pull.service runs: fetch the merged
                  commit, check the settings at --repo's place in it as
                  settings check does, and move the checkout there only
                  when they pass. A refused commit stays out, and the last
                  good one stays live: the refusal and every problem are
                  kept in --state for industry status, and it exits 78. One that
                  cannot be fetched, checked or moved exits 1
  settings finish-pull
                  what industry-pull.service runs when its git pull fails:
                  when each change in the checkout that is in the way is the
                  one that comes in, by content, bring the checkout forward
                  and name those files. Any other change stops it with 1,
                  and nothing is touched. It fetches nothing
  workshop lock   the file that a workshop create of this release locks while it
                  has the workshop's container. industry upgrade asks it of
                  the release it puts in place
  read on         read a factory of [workshop] over HTTPS and never again by
                  MCP, when a read fails either: shows the pin of its
                  certificate, asks, starts its read server, gives each
                  reader a key and reads once with it. Stopped before its
                  end, the factory is read by MCP as before, and the same
                  command goes on. --yes gives the pin you say yes to, where
                  there is no terminal
  read learn      take another certificate of a factory for its own, after a
                  yes to its pin. read keys comes after it
  read keys       a new key for each reader of a factory
  read first      a new record for a factory whose own was lost: it is read by
                  MCP then. Asks, on a terminal alone
  read confirm    a factory's read port stays shut once its machine stood for
                  an hour. Names each such factory and since when it stood,
                  asks for each whether it was only off, and starts its read
                  server. Asks, on a terminal alone
  read pass       what industry-read-pass.timer runs every hour: compares and
                  renews what the factories are read by
  version         the release this program is, as vX.Y.Z
  On a host init set up, run as root without --repo, the factory commands
  run as industry with that factory's secrets, workshop create and annex
  apply as root with millwright's";

// The statuses the host commands end with, named: 1, 64, 77 and 78, the
// same statuses as the binary's own in main.rs, with the meanings
// docs/contract.md gives in "Exit statuses". They live in this file, not in
// a file of their own: the surface generator reads the consts of a file
// only when its text names `ExitCode::`.
pub const EX_FAILED: u8 = 1;
pub const EX_USAGE: u8 = 64;
pub const EX_REFUSED: u8 = 77;
pub const EX_CONFIG: u8 = 78;

pub(super) fn say(line: &str) {
    #[cfg(test)]
    tests::said(line);
    let line = provision::entry(line);
    provision::tell(std::io::stderr(), &format!("{}{line}\n", prefix(&line)));
}

/// What stands before `line`: nothing where a person copies it whole, the
/// App setup's link into a browser or a command into a shell.
fn prefix(line: &str) -> &'static str {
    let whole = ["data:text/html;base64,", creds::TO_COPY];
    match whole.iter().any(|start| line.starts_with(start)) {
        true => "",
        false => "industry: ",
    }
}

/// Whether `/proc/self/status` says the process is root.
pub fn is_root(status: &str) -> bool {
    provision::layout::effective_uid(status) == Some(0)
}

/// The host the commands act on: the machine itself. A test of this module
/// puts it in a folder of the test's ([`tests`]), whose owner the commands
/// then run as, as root runs them.
fn host() -> Layout {
    #[cfg(test)]
    if let Some(l) = tests::host() {
        return l;
    }
    Layout::system()
}

/// The settings of the host `l`, loaded as root loads them
/// ([`provision::layout::load_settings`]): from a copy of root's own, kept while
/// they are, when the command runs as root. None before init has run.
pub(super) fn host_settings(l: &Layout) -> Result<Option<Loaded>, String> {
    match provision::layout::load(l)? {
        Some(a) => industry_host::load(l, &industry_host::settings_dir(l, &a)).map(Some),
        None => Ok(None),
    }
}

/// Whether the command runs as root, as a test does on the host of its own.
fn runs_as_root() -> bool {
    #[cfg(test)]
    if tests::host().is_some() {
        return true;
    }
    is_root(&std::fs::read_to_string("/proc/self/status").unwrap_or_default())
}

fn root() -> Result<(), ExitCode> {
    if runs_as_root() {
        Ok(())
    } else {
        say("run it with sudo");
        Err(ExitCode::from(EX_REFUSED))
    }
}

/// `industry read` and its order, but for `leave`.
fn read(rest: &[String]) -> Option<ExitCode> {
    let order = reads::Order::parse(rest)?;
    if let Err(refused) = root() {
        return Some(refused);
    }
    let (why, status) = match reads::run(&host(), &order) {
        Ok(()) => return code(0),
        Err(reads::Stop::Settings(why)) => (why, EX_CONFIG),
        Err(reads::Stop::Failed(why)) => (why, EX_FAILED),
    };
    why.lines().for_each(say);
    code(status)
}

/// `industry read leave`, on a host init set up.
fn read_leave() -> ExitCode {
    if let Err(refused) = root() {
        return refused;
    }
    match reads::leave(&host()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            say(&why);
            ExitCode::from(EX_FAILED)
        }
    }
}

/// `workshop create` on a host init set up: run as root, without `--repo`.
/// `--new-gate-key` goes on to that run.
/// `workshop lock` prints the file of the lock that a run of it takes, by which
/// an upgrade knows that this release takes one.
fn workshop(rest: &[String]) -> Option<ExitCode> {
    if rest == ["lock"] {
        let at = service_containers::workshop::lock_file(&Layout::system());
        println!("{}", at.display());
        return code(0);
    }
    let (command, more) = rest.split_first()?;
    if command != "create" || !(more.is_empty() || more == ["--new-gate-key"]) {
        return None;
    }
    let elevate = |l: &Layout, dir: &Path, layer: bool| {
        let mut line = elevate_workshop(l, dir, layer);
        line.extend_from_slice(more);
        line
    };
    elevated(elevate, "workshop create")
}

/// What `industry wizard create` answers, whatever follows it: 2.1 removed
/// the ticket wizard (#2745), and a script of a 2.0 host that still runs
/// the command learns why it fails. Deprecated: this answer is for removal
/// in v3.0, when the command is unknown as any other.
const WIZARD_REMOVED: &str = "wizard create: the ticket wizard was removed in industry 2.1, \
    and there is nothing to create; file tickets as issues of the product repository \
    (deploy/README.md, \"The ticket wizard from 2.0\")";

/// `industry wizard create`: [`WIZARD_REMOVED`] and a failure. Deprecated:
/// for removal in v3.0.
fn wizard_removed() -> ExitCode {
    say(WIZARD_REMOVED);
    ExitCode::from(EX_FAILED)
}

/// What `industry remanufacture` answers, whatever follows it: 2.3 removed
/// it (#3127), and a script or a person that still runs it learns why it
/// fails. Deprecated: this answer is for removal in v3.0, when the command
/// is unknown as any other.
const REMANUFACTURE_REMOVED: &str = "remanufacture: removed in industry 2.3, and nothing was \
    read or written; it is to come back as a plugin (docs/contract.md, \"Remanufacture is \
    removed\")";

/// `industry remanufacture`: [`REMANUFACTURE_REMOVED`] and a failure.
/// Deprecated: for removal in v3.0.
fn remanufacture_removed() -> ExitCode {
    say(REMANUFACTURE_REMOVED);
    ExitCode::from(EX_FAILED)
}

/// What the known forms of `industry fleet` answer since 2.4. Deprecated:
/// the names stand until v3.0 (`api/frozen-2.x.txt`), when the command is
/// unknown as any other.
const FLEET_NOTHING: &str = "fleet: does nothing since industry 2.4; move the host with \
    industry upgrade, and each factory with industry factory upgrade";

/// The forms of `industry fleet` that are taken, and only these.
const FLEET_FORMS: [&str; 3] = [
    "industry fleet unlock <industry>",
    "industry fleet unlock --force <industry>",
    "industry fleet status <industry>",
];

/// `industry fleet`: a form of [`FLEET_FORMS`] says [`FLEET_NOTHING`] and
/// ends with 0. It opens no file and no lock. Anything else is a usage
/// error. Deprecated: for removal in v3.0.
fn fleet_nothing(rest: &[String]) -> ExitCode {
    let args: Vec<&str> = rest.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["unlock" | "status", i] | ["unlock", "--force", i] if settings::is_name(i) => {
            say(FLEET_NOTHING);
            ExitCode::SUCCESS
        }
        _ => {
            say("the fleet commands, which do nothing since industry 2.4, are:");
            FLEET_FORMS.iter().for_each(|l| say(l));
            ExitCode::from(EX_USAGE)
        }
    }
}

/// `annex apply [<name>]` on a host init set up: run as root, without
/// `--repo`. The name goes on as given: `main.rs` takes it or refuses it
/// with the registry's sentence.
fn annex(rest: &[String]) -> Option<ExitCode> {
    let name = match rest {
        [apply] if apply == "apply" => None,
        [apply, name] if apply == "apply" && !name.starts_with('-') => Some(name.as_str()),
        _ => return None,
    };
    let command = match name {
        Some(name) => format!("annex apply {name}"),
        None => "annex apply".to_owned(),
    };
    elevated(|l, dir, layer| elevate_annex(l, dir, layer, name), &command)
}

/// Run what `elevate` names through `systemd-run` as root, on a host init
/// set up, when this is root; None otherwise, for `main.rs` to parse.
/// A run a termination signal stopped is a failure with the words of
/// [`creds::stopped_host`]: systemd counts such an end as clean, so the
/// exit code alone would say the run finished (#2942).
fn elevated(
    elevate: impl Fn(&Layout, &Path, bool) -> Vec<String>,
    command: &str,
) -> Option<ExitCode> {
    let l = Layout::system();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let a = provision::layout::load(&l).ok().flatten()?;
    if !is_root(&status) {
        return None;
    }
    let dir = industry_host::settings_dir(&l, &a);
    let layer = l
        .credstore()
        .join(creds::layer(Some(settings::MILLWRIGHT)))
        .is_file();
    let ran = std::process::Command::new("systemd-run")
        .args(elevate(&l, &dir, layer))
        .status();
    Some(match ran {
        Ok(s) => match creds::end(s.code()) {
            creds::End::Stopped => {
                say(&creds::stopped_host(command));
                ExitCode::from(EX_FAILED)
            }
            creds::End::Code(c) => ExitCode::from(u8::try_from(c).unwrap_or(1)),
        },
        Err(e) => {
            say(&format!("systemd-run: {e}"));
            ExitCode::from(EX_FAILED)
        }
    })
}

/// The factory commands a host's `industry factory …` may run: the names
/// `main.rs` parses, taken from the one list in `industry_host::Op`
/// so the two cannot drift apart. A name added to `Op` is the host's name
/// too; a hand-kept array here would be a command the host refused and no
/// test noticed.
pub fn factory_ops() -> [&'static str; 9] {
    industry_host::Op::NAMES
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
    if needs.github && needs.app_key {
        say(
            "waiting for [adapter] app_id in industry.toml: merge the [adapter] app_id lines in \
             the settings repository and let the merge reach this host \
             (sudo systemctl start industry-pull)",
        );
    } else if needs.github {
        say(
            "waiting for [adapter] app_id in industry.toml: sudo industry github setup makes or \
             takes the app and prints the lines; merge them in the settings repository and let \
             the merge reach this host (sudo systemctl start industry-pull)",
        );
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
        return match provision::layout::load(&l) {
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
                .and_then(|t| provision::layout::parse(&t))
            {
                Ok(a) => a,
                Err(e) => {
                    say(&format!("{}: {e}", path.display()));
                    return code(78);
                }
            };
            init::run(&r, &l, Some(&crate::tag()), Some(a), &mut Never, &mut say)
        }
        None => init::run(&r, &l, Some(&crate::tag()), None, &mut Terminal, &mut say),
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
    let Ok(Some(loaded)) = host_settings(l) else {
        return;
    };
    if industry_host::pending(
        &loaded.settings.skills,
        &industry_host::installed(&l.skills()),
    ) {
        let tag = crate::tag();
        say(&format!(
            "the skills repositories of the settings are not in place: sudo industry upgrade \
             --version {tag} puts {tag} in place again with them"
        ));
    }
}

/// The units from this program and the current settings, for `upgrade` and
/// after every pull.
fn units(l: &Layout) -> ExitCode {
    match init::units_only(&System, l, Some(&crate::tag()), &mut say) {
        Ok(_) => ExitCode::SUCCESS,
        Err(Stop::Settings(e)) => {
            e.lines().for_each(say);
            ExitCode::from(EX_CONFIG)
        }
        Err(Stop::Failed(e)) => {
            e.lines().for_each(say);
            ExitCode::from(EX_FAILED)
        }
    }
}

/// `industry doctor [--project NAME]`: the flag overrides the setting for
/// this run, on the port and in the preflight's words. A value that is not
/// a name stops the command before it asks anything.
fn doctor(args: &[String]) -> Option<ExitCode> {
    let project = parse_doctor_args(args)?;
    if let Err(e) = crate::check_project(project.as_deref()) {
        say(&e);
        return code(EX_USAGE);
    }
    if let Err(c) = root() {
        return Some(c);
    }
    Some(doctor_run(project.as_deref(), preflight::gather))
}

/// The arguments of `industry doctor`: Some with the `--project` of the
/// run, None for anything else, which is the usage.
fn parse_doctor_args(args: &[String]) -> Option<Option<String>> {
    let mut it = args.iter();
    let mut project = None;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--project" => project = Some(it.next()?.clone()),
            _ => return None,
        }
    }
    Some(project)
}

/// The project of a run: the `--project` flag over `[backend] project`.
/// None when neither names one. Doctor and upgrade resolve it the same way,
/// so the port and the preflight's words agree on one value.
pub fn want_project(flag: Option<&str>, settings: Option<&settings::Settings>) -> Option<String> {
    flag.map(str::to_owned).or_else(|| {
        settings
            .and_then(|s| match &s.backend {
                settings::Backend::Incus { project, .. } => project.as_deref(),
            })
            .map(str::to_owned)
    })
}

/// The host's memory in whole GiB, from `/proc/meminfo`'s `MemTotal`.
fn host_memory_gib() -> Option<u32> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kib: u64 = text
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))?
        .trim()
        .strip_suffix("kB")?
        .trim()
        .parse()
        .ok()?;
    u32::try_from(kib / (1024 * 1024)).ok()
}

/// The doctor's run, which asks `gather` what the host is.
fn doctor_run(
    project: Option<&str>,
    gather: impl FnOnce(&OnProject) -> Result<preflight::Facts, String>,
) -> ExitCode {
    let l = host();
    // The settings are read before the host is asked: `[backend] project`
    // is what the port carries and what the warning compares against.
    let loaded = host_settings(&l).transpose();
    let settings = loaded
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .map(|loaded| &loaded.settings);
    let want = want_project(project, settings);
    let src = want.as_ref().map(|_| {
        if project.is_some() {
            preflight::Want::Flag
        } else {
            preflight::Want::Setting
        }
    });
    let r = OnProject::new(want.clone());
    let facts = match gather(&r) {
        Ok(f) => f,
        Err(e) => {
            say(&e);
            return ExitCode::from(EX_CONFIG);
        }
    };
    let report = preflight::check(&facts, None, want.as_deref().zip(src));
    for w in &report.warnings {
        say(w);
    }
    let mut bad = report.problems;
    bad.extend(upgrade::unfinished(&l, &crate::tag()));
    match loaded {
        Some(Ok(loaded)) => {
            let s = &loaded.settings;
            if let Ok(b) = settings::bridge::bridge(s) {
                bad.extend(preflight::clashes(&facts, b));
            }
            if let Err(lines) = industry_host::doctor(&r, &l, s, &mut say) {
                bad.extend(lines);
            }
            bad.extend(industry_host::sizes(&r, s, &mut say));
            let cpus = std::thread::available_parallelism()
                .map_or(0, |n| u32::try_from(n.get()).unwrap_or(u32::MAX));
            match host_memory_gib() {
                Some(gib) if cpus > 0 => industry_host::fits(s, cpus, gib)
                    .iter()
                    .for_each(|n| say(n)),
                _ => say(
                    "the host's CPUs or memory could not be read: the factories' sizes are not checked against it",
                ),
            }
        }
        Some(Err(e)) => {
            bad.push(e);
            bad.extend(industry_host::workshop_held(&l, "the settings do not load"));
        }
        None => bad.push("init has not run on this host".to_owned()),
    }
    if bad.is_empty() {
        say("all is well");
        ExitCode::SUCCESS
    } else {
        bad.iter().for_each(|b| say(b));
        ExitCode::from(EX_FAILED)
    }
}

fn secrets(args: &[String]) -> Option<ExitCode> {
    let (sub, rest) = args.split_first()?;
    let (mut name, mut factory) = (None, None);
    let mut unset_names: Vec<String> = Vec::new();
    let mut line: Option<usize> = None;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--factory" => factory = Some(it.next()?.clone()),
            "--line" if sub == "unset" && line.is_none() => line = Some(it.next()?.parse().ok()?),
            n if sub == "unset" => unset_names.push(n.to_owned()),
            n if name.is_none() && (sub == "set" || sub == "renew" && factory.is_none()) => {
                name = Some(n.to_owned())
            }
            _ => return None,
        }
    }
    // Names or one line: the numbers move when a name goes.
    if sub == "unset" && unset_names.is_empty() == line.is_none() {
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
        "renew" => {
            let name = name.filter(|_| factory.is_none())?;
            let loaded = host_settings(&l)
                .and_then(|s| s.ok_or_else(|| "init has not run on this host".to_owned()));
            let done = loaded.and_then(|loaded| {
                let s = &loaded.settings;
                creds::renew(
                    &OnProject::new(want_project(None, Some(s))),
                    &l,
                    s,
                    &name,
                    &mut say,
                )
            });
            match done {
                Ok(()) => code(0),
                Err(e) => {
                    say(&e);
                    code(1)
                }
            }
        }
        "unset" => {
            let names: Vec<&str> = unset_names.iter().map(String::as_str).collect();
            let done = match line {
                Some(n) => creds::unset_line(&r, &l, None, factory.as_deref(), n, &mut say),
                None => creds::unset(&r, &l, None, factory.as_deref(), &names, &mut say),
            };
            match done {
                Ok(()) => code(0),
                Err(e) => {
                    say(&e);
                    code(1)
                }
            }
        }
        "list" => {
            let mut show = |name: &str| println!("{name}");
            match creds::list(&r, &l, factory.as_deref(), &mut show, &mut say) {
                Ok(()) => code(0),
                Err(e) => {
                    say(&e);
                    code(1)
                }
            }
        }
        _ => None,
    }
}

/// `industry github setup …` and `industry github check`.
fn github(args: &[String]) -> Option<ExitCode> {
    let (sub, rest) = args.split_first()?;
    let mut o = GithubOptions::default();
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
    let stop = |e: &str, status| {
        e.lines().for_each(say);
        code(status)
    };
    let (l, r) = (host(), System);
    let a = match provision::layout::load(&l) {
        Ok(Some(a)) => a,
        Ok(None) => return stop("init has not run on this host", EX_CONFIG),
        Err(e) => return stop(&e, EX_CONFIG),
    };
    let loaded = match industry_host::load(&l, &industry_host::settings_dir(&l, &a)) {
        Ok(loaded) => loaded,
        Err(e) => return stop(&e, EX_CONFIG),
    };
    let secrets = match creds::read(&r, &l, &creds::layer(None)) {
        Ok(t) => t,
        Err(e) => return stop(&e, EX_FAILED),
    };
    let refused = settings::refused_secrets(&secrets);
    if !refused.is_empty() {
        return stop(&refused.join("\n"), EX_CONFIG);
    }
    let on = On {
        r: &r,
        l: &l,
        s: &loaded.settings,
        dir: loaded.dir(),
        settings_url: &a.settings_url,
    };
    if sub == "check" {
        return code(github_check(&on, &secrets, o.factory.as_ref()));
    }
    match industry_host::adapter_app_setup(&on, &o, &mut Terminal, &mut RealClock, &mut say) {
        Ok(_) => code(0),
        Err(GithubStop::NoOne(e)) => stop(&e, EX_CONFIG),
        Err(GithubStop::Failed(e)) => stop(&e, EX_FAILED),
    }
}

/// `industry github check`, said, and its status: every app, or `factory`'s.
fn github_check(on: &On<System>, secrets: &str, factory: Option<&String>) -> u8 {
    let industry = factory
        .is_none()
        .then(|| industry_host::github_check(on, secrets));
    let own = on.s.factories.iter().filter(|(_, f)| f.app.is_some());
    let own: Vec<&String> = match factory {
        Some(name) => vec![name],
        None => own.map(|(name, _)| name).collect(),
    };
    let own = own.into_iter().map(|name| {
        creds::read(on.r, on.l, &creds::layer(Some(name)))
            .map_err(GithubStop::Failed)
            .and_then(|text| industry_host::github_check_factory(on, name, &text))
    });
    let mut status = 0;
    for report in industry.into_iter().chain(own) {
        match report {
            Ok(report) => {
                report.lines.iter().for_each(|l| say(l));
                if !report.ok() && status == 0 {
                    status = EX_FAILED;
                }
            }
            Err(e) => {
                e.to_string().lines().for_each(say);
                status = EX_CONFIG;
            }
        }
    }
    status
}

fn developer(args: &[String]) -> Option<ExitCode> {
    let [sub, name] = args else { return None };
    if sub != "key" {
        return None;
    }
    if let Err(c) = root() {
        return Some(c);
    }
    let (l, r) = (host(), System);
    let loaded = match host_settings(&l) {
        Ok(Some(loaded)) => loaded,
        Ok(None) => {
            say("init has not run on this host");
            return code(78);
        }
        Err(e) => {
            e.lines().for_each(say);
            return code(78);
        }
    };
    let people = &loaded.settings.developers;
    Some(developer_key_on(
        &r,
        &l,
        people,
        name,
        &mut std::io::stdout(),
        &mut say,
    ))
}

/// `industry developer key` once the settings are read: init's answers say
/// the gateway's name. The runner, the host and both outputs are given,
/// public for the wiring test.
pub fn developer_key_on<R: provision::create::Runner>(
    r: &R,
    l: &Layout,
    people: &std::collections::BTreeMap<String, settings::Developer>,
    name: &str,
    out: &mut impl std::io::Write,
    say: &mut impl FnMut(&str),
) -> ExitCode {
    let answers = provision::layout::load(l).map(|a| a.and_then(|a| a.names));
    let suffix = answers
        .as_ref()
        .map(Option::as_deref)
        .map_err(|e| e.as_str());
    match creds::developer_key(r, l, people, name, suffix, out, say) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            say(&e);
            ExitCode::from(EX_FAILED)
        }
    }
}

/// `industry settings finish-pull --checkout DIR`: what the unit of the
/// settings pull runs when git stopped it. The words of git stand above
/// these in the journal.
fn finish_pull(args: &[String]) -> Option<ExitCode> {
    let [flag, dir] = args else {
        return None;
    };
    if flag != "--checkout" {
        return None;
    }
    match industry_host::finish_pull(&System, Path::new(dir)) {
        Ok(files) => {
            say(&format!(
                "the settings checkout is brought forward: what {} held is what was merged",
                files.join(", ")
            ));
            code(0)
        }
        Err(e) => {
            say(&e);
            code(EX_FAILED)
        }
    }
}

/// `industry settings pull --checkout DIR --repo DIR --state DIR`: what
/// `industry-pull.service` runs (tehas-app/tehas-industry#3458). It fetches
/// the merged commit into the upstream branch's ref, judges that commit's
/// settings in `--repo`'s place within it as `industry settings check`
/// does, and brings the checkout to it only when they pass. A commit
/// refused stays out, and the last one that passed stays live: the
/// refusal, with every problem, is kept in `--state`, where `industry
/// status` on the host reads it; the loop says to the factories only that
/// the pull is failing. The pull ends with 78. One that cannot be fetched, judged or brought ends with 1, as
/// `finish-pull` does.
///
/// A refused commit is judged again on each run, as a plugin's repository
/// may answer later. Its problems go to the journal on the first run that
/// refuses it; a later run that refuses the same commit says one line.
///
/// It never ends with 64, not even for arguments it does not take: the unit
/// takes 64 for an industry without this command, and pulls unchecked then.
fn pull(args: &[String]) -> Option<ExitCode> {
    let Some((checkout, repo, state)) = pull_args(args) else {
        say(
            "usage: industry settings pull --checkout DIR --repo DIR --state DIR \
             (the checkout is left as it is)",
        );
        return code(EX_FAILED);
    };
    let Ok(within) = repo.strip_prefix(&checkout) else {
        say(&format!(
            "{} is not in the settings checkout {}",
            repo.display(),
            checkout.display()
        ));
        // Not 64: the unit takes 64 for an industry without this command,
        // and pulls unchecked then.
        return code(EX_FAILED);
    };
    let r = System;
    // One pull at a time, and first the end of one that was cut.
    let work = match industry_host::pull_open(&r, &checkout) {
        Ok(work) => work,
        Err(e) => {
            say(&format!("the settings checkout is not pulled: {e}"));
            return code(EX_FAILED);
        }
    };
    if let Some(to) = &work.ended {
        say(&format!(
            "a settings pull that was cut is at its end: the settings checkout is at {to}, checked"
        ));
    }
    let say_left = || {
        for at in work.left() {
            say(&format!(
                "{} is a folder that the settings do not have any more, and it could not be \
                 deleted: delete it. It stops no pull",
                at.display()
            ));
        }
    };
    say_left();
    let (live, to) = match industry_host::pull_fetch(&r, &checkout) {
        Ok(industry_host::PullComes::Commit { live, to }) => (live, to),
        Ok(industry_host::PullComes::Nothing) => {
            // No commit comes in, so none is refused.
            if let Err(e) = industry_host::pull_clear(&state) {
                say(&e);
                return code(EX_FAILED);
            }
            return code(0);
        }
        Err(e) => {
            say(&format!("the settings checkout is left as it is: {e}"));
            return code(EX_FAILED);
        }
    };
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    // The checkout as the commit will leave it is made in a folder of this
    // run's own, locked as the check's copy is, so a pull that was killed
    // leaves it to the next one's clearing. What is judged there is what is
    // brought live.
    let tree = std::env::temp_dir().join(format!("{PULL}{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tree);
    let mut staged = None;
    let judged = match own_folder(&tree) {
        Ok(_held) => {
            let commit = tree.join("commit");
            match industry_host::pull_stage(&r, &checkout, within, &to, &commit) {
                Ok(s) => {
                    staged = Some(s);
                    judge_on(
                        &status,
                        &host(),
                        &commit.join(within),
                        None,
                        Asker::Pull {
                            confirms: &pull_confirms(&to, within),
                        },
                        &mut say,
                    )
                }
                Err(e) => Judged::Failed(e),
            }
        }
        Err(e) => Judged::Failed(format!("{}: {e}", tree.display())),
    };
    let _ = std::fs::remove_dir_all(&tree);
    if !is_root(&status) {
        settings::clear_left(|n| check_pid(n).or_else(|| pull_pid(n)), &mut say);
    }
    let staged = match judged {
        Judged::Good => staged.expect("what was judged was staged"),
        Judged::Failed(e) => {
            say(&format!(
                "the settings checkout is left as it is: the settings at {to} could not be checked: {e}"
            ));
            return code(EX_FAILED);
        }
        Judged::Refused { problems, later } => {
            let before = industry_host::pull_refused(&state).ok().flatten();
            if before.is_some_and(|b| b.commit == to && b.live == live) {
                say(&format!(
                    "the settings at {to} are still refused, with {} problems, so the checkout stays at {live}",
                    problems.len()
                ));
            } else {
                say(&format!(
                    "the settings at {to} are refused, so the checkout stays at {live}:"
                ));
                problems
                    .iter()
                    .flat_map(|p| p.lines())
                    .for_each(|line| say(&format!("  {line}")));
                later.iter().for_each(|l| say(l));
            }
            let at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
            let refusal = wire::PullRefused {
                commit: to,
                live,
                at,
                problems,
            };
            if let Err(e) = industry_host::pull_refuse(&state, &refusal) {
                say(&format!("the refusal is not kept for the loop: {e}"));
            }
            return code(EX_CONFIG);
        }
    };
    if let Err(e) = industry_host::pull_clear(&state) {
        say(&e);
        return code(EX_FAILED);
    }
    let brought = industry_host::pull_bring(&r, &checkout, &work, &staged);
    say_left();
    match brought {
        Ok(files) if files.is_empty() => {
            say(&format!("the settings checkout is at {to}, checked"));
            code(0)
        }
        Ok(files) => {
            say(&format!(
                "the settings checkout is at {to}, checked, and brought forward: what {} held is what was merged",
                files.join(", ")
            ));
            code(0)
        }
        Err(e) => {
            say(&e);
            code(EX_FAILED)
        }
    }
}

/// The checkout, the settings' folder and the state folder of
/// `industry settings pull`'s arguments, each given once, or None.
fn pull_args(args: &[String]) -> Option<(PathBuf, PathBuf, PathBuf)> {
    let (mut checkout, mut repo, mut state) = (None, None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let slot = match a.as_str() {
            "--checkout" => &mut checkout,
            "--repo" => &mut repo,
            "--state" => &mut state,
            _ => return None,
        };
        if slot.is_some() {
            return None;
        }
        *slot = Some(PathBuf::from(it.next()?));
    }
    Some((checkout?, repo?, state?))
}

/// `industry settings check --repo <dir> [--secrets <dir>]`: the settings
/// after `industry upgrade`'s rewrite, judged on a copy. A 1.0.x release
/// upgrading to this one asks it and runs no rewrite, and then this release
/// loads the tree as it is. So the check judges what 2.0 loads: a key 1.0
/// accepted and 2.0 removes loads with a note, and the rewrite changes no
/// key of industry.toml or factory.toml: it drops a factory's setting under
/// millwright's old name, which tehas refuses, and moves the app's ID, which
/// [`unmoved_app_id`] requires before such an upgrade. The check passes a
/// line under millwright's old name as one the rewrite drops (`cargo xtask
/// config-check` says it as a `changed` line), but a 1.0.x upgrade leaves it
/// in place and tehas 2.0 refuses it. So such a line must leave
/// instance.env before a factory moves to tehas 2.0.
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
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    check_settings_on(&status, &Layout::system(), &given, secrets.as_deref())
}

/// `check_settings` with the process `status` and the host `l` given,
/// public for the wiring test: a written status and a temporary layout
/// stand for the root run that judges the upgrade's copy, without one.
///
/// A 1.0.x tree is judged as the upgrade leaves it: rewritten, on a copy,
/// so the check never writes the settings it is given. Every tree is
/// judged as it is otherwise, whoever runs the check and wherever the
/// copy is: 2.1's own upgrade's copy in root's folder, a released 2.0
/// program's copy in the home folder, and a clone given by hand alike. A
/// tree that holds 2.0's names for Obeya's settings is refused with the
/// load's own sentences, one per name and file, each naming the deploy
/// guide's "Obeya from 2.0", and nothing is written. Only the tree given
/// is judged: industry v2.1.0's upgrade hands over a copy it has already
/// taken those names out of, so that copy passes, and v2.1.0 then takes
/// them out of the checkout itself, as the guide says.
pub fn check_settings_on(
    status: &str,
    l: &Layout,
    given: &Path,
    secrets: Option<&Path>,
) -> Option<ExitCode> {
    let checked = judged_code(judge_on(status, l, given, secrets, Asker::Check, &mut say));
    // Last: an upgrade reads the first line of a check as why it refused.
    if !is_root(status) {
        settings::clear_left(check_pid, &mut say);
    }
    checked
}

/// What the settings check made of a tree.
enum Judged {
    Good,
    /// Every problem, in the check's words, and what is said after them
    /// (the rewrite's changes, the notes, the doubts): 78. They come in
    /// that order, as `industry upgrade` reads the first line alone of what
    /// a check writes on stderr.
    Refused {
        problems: Vec<String>,
        later: Vec<String>,
    },
    /// The check could not run: 1.
    Failed(String),
}

/// Who asks for the judgement, which sets what the check reads and what a
/// plugin's line tells a person to run.
#[derive(Clone, Copy)]
enum Asker<'a> {
    /// `industry settings check`. It reads the kept vouched sets of the
    /// annexes' pinned releases, and a plugin's line names the folder of
    /// the settings given in the command that confirms its version.
    Check,
    /// The settings pull, which runs as the industry user. The kept vouched
    /// sets are root's alone ([`service_containers::annex_releases`]): a
    /// release's set is written by `annex apply`, which holds the same guard
    /// against the set it vouches for, so a set the pull does not read is
    /// one it leaves to that guard, as the check leaves a release not
    /// applied yet. The commit it judges is in no folder on the host, and
    /// the live checkout is still at the last good one, so a plugin's line
    /// says `confirms` ([`pull_confirms`]).
    Pull { confirms: &'a str },
}

/// Say what `judged` holds that is not said yet, and end with its status.
fn judged_code(judged: Judged) -> Option<ExitCode> {
    match judged {
        Judged::Good => code(0),
        Judged::Refused { problems, later } => {
            problems.iter().flat_map(|p| p.lines()).for_each(say);
            later.iter().for_each(|l| say(l));
            code(EX_CONFIG)
        }
        Judged::Failed(e) => {
            say(&e);
            code(EX_FAILED)
        }
    }
}

/// [`check_settings_on`]'s judgement, with what is said of a tree that
/// passes (the rewrite's changes, the notes, the good word) given to
/// `say`, for `asker`. A run as another user than root leaves
/// the copy of a killed run to [`settings::clear_left`], which the caller
/// runs once it has said the judgement, so the clearing's lines come last.
fn judge_on(
    status: &str,
    l: &Layout,
    given: &Path,
    secrets: Option<&Path>,
    asker: Asker<'_>,
    say: &mut dyn FnMut(&str),
) -> Judged {
    let scratch = match check_scratch(status, l) {
        Ok(scratch) => scratch,
        Err(e) => return Judged::Failed(e),
    };
    // Root's copy has a lock of its own, taken before the copy is made and
    // held while the check runs: a load as root leaves the copy while it is
    // held, and clears it once a killed check has let go (#2357).
    if is_root(status) {
        let _held = match check_lock(&scratch) {
            Ok(held) => held,
            Err(e) => return Judged::Failed(e),
        };
        let _ = std::fs::remove_dir_all(&scratch);
        let judged = judge_rewritten(given, &scratch, secrets, asker, say);
        let _ = std::fs::remove_dir_all(&scratch);
        return judged;
    }
    let _ = std::fs::remove_dir_all(&scratch);
    let _held = match own_folder(&scratch) {
        Ok(held) => held,
        Err(e) => return Judged::Failed(format!("{}: {e}", scratch.display())),
    };
    let judged = judge_rewritten(given, &scratch.join("settings"), secrets, asker, say);
    let _ = std::fs::remove_dir_all(&scratch);
    judged
}
/// Make the temporary folder `at`, this user's alone and never one found
/// there, with its lock ([`settings::hold_folder`]) to keep while it is used.
fn own_folder(at: &Path) -> std::io::Result<Option<std::fs::File>> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(at)?;
    Ok(settings::hold_folder(at))
}

/// What the name of each copy of the settings check begins with.
const CHECK: &str = "industry-settings-check-";

/// The process id in `name`, if it is the name of a check's copy.
fn check_pid(name: &str) -> Option<u32> {
    let pid: u32 = name.strip_prefix(CHECK)?.parse().ok()?;
    // Written again, so that `+7` and `007` are no numbers of ours.
    (name == format!("{CHECK}{pid}")).then_some(pid)
}

/// What a plugin's line of the settings pull tells a person to run, so that
/// this host's record follows what its repository says now: the check of
/// the commit `to` that came in, with `within` the settings' place in the
/// repository. The live checkout is still at the last good commit, so a
/// check of it judges none of the commit's entries. The next pull checks
/// that commit again by itself.
fn pull_confirms(to: &str, within: &Path) -> String {
    let dir = match within.as_os_str().is_empty() {
        true => "DIR a clone of the settings repository".to_owned(),
        false => format!(
            "DIR the folder {} in a clone of the settings repository",
            within.display()
        ),
    };
    format!(
        "`sudo industry settings check --repo DIR`, with {dir} at the commit {to} \
         (the next settings pull checks that commit again by itself)"
    )
}

/// What the name of each folder of the settings pull's commit begins with.
const PULL: &str = "industry-settings-pull-";

/// The process id in `name`, if it is the name of a pull's folder.
fn pull_pid(name: &str) -> Option<u32> {
    let pid: u32 = name.strip_prefix(PULL)?.parse().ok()?;
    (name == format!("{PULL}{pid}")).then_some(pid)
}

/// What the name of each folder of bootstrap's downloads begins with.
const STAGING: &str = "industry-bootstrap-";

/// The process id in `name`, if it is the name of a [`staging_dir`].
fn staging_pid(name: &str) -> Option<u32> {
    let (pid, nanos) = name.strip_prefix(STAGING)?.split_once('-')?;
    let (pid, nanos): (u32, u32) = (pid.parse().ok()?, nanos.parse().ok()?);
    (name == format!("{STAGING}{pid}-{nanos:09}")).then_some(pid)
}

/// The lock of the settings check's copy in root's folder, taken: the
/// file of the copy's name and `.lock`, taken away when this is dropped,
/// and let go of last.
struct CheckLock {
    path: PathBuf,
    file: std::fs::File,
}

impl Drop for CheckLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = self.file.unlock();
    }
}

/// Make and take the lock of the check's copy `scratch`. A lock already
/// at its name is never taken away: a load's clearing may hold it and go on
/// to clear what is under the name. One no command holds, which a check of
/// the same number left, is taken as it is; one held is waited on a while,
/// as the clearing takes it away, and then the check stops, saying another
/// command holds it. A load's clearing may also take the lock in the moment
/// between its file being made and taken, so it is tried a few times. A
/// link, a pipe, a folder or anything else that is not a file at the lock's
/// name is no lock: nothing holds it or takes it away, so the check stops
/// at once, saying what it found.
fn check_lock(scratch: &Path) -> Result<CheckLock, String> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let mut path = scratch.as_os_str().to_owned();
    path.push(".lock");
    let path = PathBuf::from(path);
    for _ in 0..20 {
        let file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(file) => Some(file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if let Ok(m) = std::fs::symlink_metadata(&path)
                    && let Some(what) = not_a_lock(&m)
                {
                    return Err(no_lock(&path, what));
                }
                // Opened with no link followed and no wait on a pipe.
                std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                    .open(&path)
                    .ok()
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        if let Some(what) = file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .and_then(|m| not_a_lock(&m))
        {
            return Err(no_lock(&path, what));
        }
        // Taken, and still the file at its name.
        if let Some(file) = file
            && file.try_lock().is_ok()
            && matches!(
                (file.metadata(), std::fs::symlink_metadata(&path)),
                (Ok(a), Ok(b)) if a.is_file() && b.is_file() && a.dev() == b.dev() && a.ino() == b.ino()
            )
        {
            return Ok(CheckLock { path, file });
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    Err(format!(
        "{}: the check's lock is held by another command",
        path.display()
    ))
}

/// What is at a lock's name when it is no lock file, as `m`, a look that
/// followed no link, says: a link, a pipe, a folder, or another thing.
fn not_a_lock(m: &std::fs::Metadata) -> Option<&'static str> {
    use std::os::unix::fs::FileTypeExt;
    let t = m.file_type();
    if t.is_file() {
        None
    } else if t.is_symlink() {
        Some("a link")
    } else if t.is_fifo() {
        Some("a pipe")
    } else if t.is_dir() {
        Some("a folder")
    } else {
        Some("a device or a socket")
    }
}

/// The check's refusal when `what` is at its lock's name `path`, which no
/// command holds as a lock: there is nothing to wait on.
fn no_lock(path: &Path, what: &str) -> String {
    format!(
        "{}: {what} is at the check's lock's name, not a lock file",
        path.display()
    )
}

/// Where `industry settings check` copies the settings it judges, for the
/// process `status` (`/proc/self/status`) describes on the host `l`. Run
/// as root, the copy root writes and loads is put in the upgrade's own
/// folder ([`Layout::upgrade`]), root's alone and made so
/// ([`upgrade::root_only`]), never in the temporary folder others may
/// write; run as another user, in the temporary folder.
pub fn check_scratch(status: &str, l: &Layout) -> Result<PathBuf, String> {
    let name = format!("{CHECK}{}", std::process::id());
    if !is_root(status) {
        // The tests of one process check at the same time. The program's own
        // folder keeps the name that the next check knows it by.
        let own = match cfg!(test) {
            true => format!("{name}-{:?}", std::thread::current().id()),
            false => name,
        };
        return Ok(std::env::temp_dir().join(own));
    }
    let dir = l.upgrade();
    upgrade::root_only(&dir)?;
    Ok(dir.join(name))
}

/// The folder of the settings that `given` stands for: itself, or the
/// host's own when it is the copy an upgrade makes of them for its check.
fn settings_judged(l: &Layout, given: &Path) -> PathBuf {
    let copy = given.starts_with(l.upgrade()) || given == l.home().join("upgrade-settings");
    match provision::layout::load(l) {
        Ok(Some(a)) if copy => industry_host::settings_dir(l, &a),
        _ => given.to_owned(),
    }
}

/// Judge the settings in `given` on a copy under `dir`, rewritten.
#[cfg(test)]
fn check_rewritten(given: &Path, dir: &Path, secrets: Option<&Path>) -> Option<ExitCode> {
    judged_code(judge_rewritten(given, dir, secrets, Asker::Check, &mut say))
}

/// [`check_rewritten`]'s judgement, as [`judge_on`] gives it.
fn judge_rewritten(
    given: &Path,
    dir: &Path,
    secrets: Option<&Path>,
    asker: Asker<'_>,
    say: &mut dyn FnMut(&str),
) -> Judged {
    // Said after what is refused: `industry upgrade` reads the first line
    // alone of what this check writes on stderr.
    let mut later: Vec<String> = match settings::copy(given, dir, true) {
        Ok(rewrite) => rewrite
            .iter()
            .flat_map(|r| &r.changes)
            .map(|c| format!("industry upgrade rewrites {c}"))
            .collect(),
        Err(e) => {
            return Judged::Refused {
                problems: vec![e],
                later: Vec::new(),
            };
        }
    };
    // The copy is root's own when root runs the check, and is loaded as
    // every other load of the settings is.
    match provision::layout::load_settings(&host(), dir) {
        Ok(loaded) => {
            let s = &loaded.settings;
            later.extend(s.notes.iter().cloned());
            later.extend(provision::lifecycle::unknown(s));
            let mut refused = provision::lifecycle::unsupported(s);
            refused.extend(provision::lifecycle::unset_required(s));
            refused.extend(service_containers::annex_refused(s));
            refused.extend(annexes_unreached(s));
            let mut notes = Vec::new();
            let mut note = |l: &str| notes.push(l.to_owned());
            refused.extend(match asker {
                Asker::Check => provision::plugin_versions_refused(
                    &provision::create::System,
                    s,
                    &settings_judged(&host(), given),
                    &mut note,
                ),
                Asker::Pull { confirms } => provision::plugin_versions_refused_as(
                    &provision::create::System,
                    s,
                    confirms,
                    &mut note,
                ),
            });
            // The plugin list against the kept vouched sets: an entry
            // naming a plugin an annex embeds has no entry of its own
            // (#2527 A3, the trust guard). It judges the copy, as every
            // check here does. The check holds no release package, so it
            // reads the kept set of each pinned release, and a release
            // not applied yet on this host names nothing here: `annex
            // apply` holds the guard against the set it vouches for,
            // before that set is written.
            if matches!(asker, Asker::Check) {
                refused.extend(industry_host::plugin_list_refused(&host(), s, dir));
            }
            let mut doubt = |l: &str| later.push(l.to_owned());
            refused.extend(match secrets {
                Some(secrets) => secrets_refused_in(s, dir, secrets, &mut doubt),
                None => host_secrets_refused(s, dir, &mut doubt),
            });
            if refused.is_empty() {
                later.iter().for_each(|l| say(l));
            }
            // On stdout, which `industry upgrade` says of a check that passed.
            for n in &notes {
                println!("industry: {n}");
            }
            if !refused.is_empty() {
                return Judged::Refused {
                    problems: refused,
                    later,
                };
            }
            // What a factory is given for the gateway's adapter listener
            // (#1773), said once its name is set; the load has checked it.
            if let Ok(([upstream, pins], _)) = settings::view::adapter_upstream(s, None) {
                say(&format!(
                    "a factory reaches the adapter listener with {upstream} and {pins}"
                ));
            }
            say("the settings are good");
            Judged::Good
        }
        Err(problems) => Judged::Refused {
            problems: problems.0,
            later,
        },
    }
}

/// What the settings check refuses of the tokens in a directory of them:
/// every problem of each of [`creds::layers`]. A directory that is not
/// there is one: the check cannot vouch for files it did not find. A line
/// that may be a value with no name goes to `say` and refuses nothing.
fn secrets_refused_in(
    s: &settings::Settings,
    repo: &Path,
    secrets: &Path,
    say: &mut impl FnMut(&str),
) -> Vec<String> {
    if !secrets.is_dir() {
        return vec![format!("{}: not a directory of secrets", secrets.display())];
    }
    let mut out = Vec::new();
    for file in creds::layers(s) {
        out.extend(provision::create::refused_in(secrets, repo, &file));
        let at = secrets.join(&file);
        if at.is_file()
            && let Ok(text) = std::fs::read_to_string(&at)
        {
            let notes = creds::doubts(&at.display().to_string(), &file, &text);
            notes.iter().for_each(|n| say(n));
        }
    }
    out
}

/// The same of the host's encrypted secrets, when this runs as root on a
/// host init set up; nothing anywhere else, where there are none to read.
/// A layer that cannot be read is said: the check cannot vouch for it. So
/// is an app ID the upgrade would still move from the shared layer into the
/// settings in `dir`: a 1.0.x program's upgrade runs no rewrite, so 2.0
/// would read no ID, and 2.0's own upgrade gives this check the settings
/// with the ID moved. So is the 1.x concierge's container
/// ([`upgrade::container_left`]), and so is a host the check cannot
/// answer about: a question not answered is no clearance. A 1.0.x
/// upgrade asks this check before it changes anything.
fn host_secrets_refused(
    s: &settings::Settings,
    dir: &Path,
    say: &mut impl FnMut(&str),
) -> Vec<String> {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let l = Layout::system();
    let mut refused = host_secrets_refused_on(&System, &status, s, dir, &l, say);
    if is_root(&status)
        && let Ok(exe) = std::env::current_exe()
    {
        let r = OnProject::new(want_project(None, Some(s)));
        refused.extend(industry_host::workshop_refused(&System, &r, &l, s, &exe));
    }
    refused
}

/// `host_secrets_refused` with the machine, the process status and the
/// layout given, public for the wiring test: a fake host answers the
/// concierge question, and a temporary layout and a written status stand
/// for the root run, without one.
pub fn host_secrets_refused_on<R: Runner>(
    r: &R,
    status: &str,
    s: &settings::Settings,
    dir: &Path,
    l: &Layout,
    say: &mut impl FnMut(&str),
) -> Vec<String> {
    if !is_root(status) || !matches!(provision::layout::load(l), Ok(Some(_))) {
        return Vec::new();
    }
    let mut out: Vec<String> = match upgrade::container_left(r) {
        Ok(line) => line.into_iter().collect(),
        Err(e) => vec![e],
    };
    let [mut shared, mut own] = [String::new(), String::new()];
    for layer in creds::layers(s) {
        match creds::read(r, l, &layer) {
            Ok(text) => {
                let notes = creds::doubts(&layer, &layer, &text);
                notes.iter().for_each(|n| say(n));
                out.extend(
                    settings::envfile::problems(&text)
                        .into_iter()
                        .chain(settings::refused_names(&text))
                        .map(|e| format!("{layer}: {e}")),
                );
                if layer == creds::layer(None) {
                    out.extend(unmoved_app_id(dir, &text));
                    shared = text;
                } else if layer == creds::layer(Some(settings::MILLWRIGHT)) {
                    own = text;
                }
            }
            Err(e) => out.push(e),
        }
    }
    // The two layers that the workshop's create reads, as it reads them.
    let secrets = provision::create::merge_tokens(&shared, &own);
    out.extend(chats_refused(s, &secrets, say));
    out
}

/// Why the settings in `dir` are refused while the shared layer, whose
/// text is `shared`, still holds an app ID the upgrade would move into
/// them, or cannot move. `settings::Rewrite::unmoved_app_id` decides, and
/// its tests are in the settings crate.
fn unmoved_app_id(dir: &Path, shared: &str) -> Option<String> {
    match settings::rewrite(dir) {
        Ok(rewrite) => rewrite.unmoved_app_id(shared),
        Err(e) => Some(e),
    }
}

/// The place of the lock of the create, upgrade, drain or undrain `rest`, or
/// the code it is refused with. None is made for a factory that is not in the settings.
fn factory_place(l: &Layout, dir: &Path, rest: &[String]) -> Result<(), u8> {
    let ["create" | "upgrade" | "drain" | "undrain", project, ..] =
        rest.iter().map(String::as_str).collect::<Vec<_>>()[..]
    else {
        return Ok(());
    };
    // systemd takes no such name for the layer of its secrets.
    if project.contains('/') {
        say(&format!(
            "no factory {project} in {}/factories",
            dir.display()
        ));
        return Err(EX_CONFIG);
    }
    // Anything else the settings refuse, the work says itself. It may load
    // what root does not: root's copy takes no link and needs room.
    let named = match provision::layout::load_settings(l, dir) {
        Ok(loaded) => loaded.settings.factories.contains_key(project),
        Err(_) => settings::is_name(project),
    };
    if named && let Err(e) = provision::lifecycle::lock_place(l, project) {
        say(&e);
        return Err(EX_FAILED);
    }
    Ok(())
}

/// A factory command on a host init set up: run as root, without `--repo`.
fn factory(rest: &[String]) -> Option<ExitCode> {
    if !factory_ops().contains(&rest.first()?.as_str()) || rest.iter().any(|a| a == "--repo") {
        return None;
    }
    let l = host();
    let a = provision::layout::load(&l).ok().flatten()?;
    if !runs_as_root() {
        return None;
    }
    let dir = industry_host::settings_dir(&l, &a);
    if let Err(refused) = factory_place(&l, &dir, rest) {
        return code(refused);
    }
    // How a factory is read is root's to write, and the work below is not
    // root's.
    let reads = match Reads::before(&l, &dir, rest) {
        Ok(reads) => reads,
        Err(why) => {
            say(&why);
            return code(EX_FAILED);
        }
    };
    // systemd-run starts the command afresh, so the person who asked is
    // passed on for a drain's or stop's hold note.
    let by = std::env::var("SUDO_USER")
        .or_else(|_| std::env::var("USER"))
        .ok();
    let unit = creds::factory_unit(rest, std::process::id());
    let mut args = vec![
        format!("--setenv=INDUSTRY_BY={}", provision::who(by.as_deref())),
        format!("--unit={unit}"),
        format!("--property=TimeoutStopSec={}", attended::end_for()),
    ];
    args.extend(elevate(&l, &dir, rest));
    let mut client = std::process::Command::new("systemd-run");
    client.args(args);
    let before = KeysBefore::of(&System, &l, &dir, rest);
    let how = attended::attend(client, &|| creds::stop_unit(&unit), &say);
    // Where its unit goes on, there is nothing to say of the keys yet.
    let ended = matches!(
        how,
        Ok(attended::Attended::Ended(Some(_)) | attended::Attended::Cut(Some(_)))
    );
    let (code, line) = attended::told(how, &unit, rest);
    line.iter().for_each(|l| say(l));
    if let Some(before) = before.filter(|_| ended) {
        before.told(&System, &l, code != 0, &mut say);
    }
    if ended && let Err(why) = reads.after(&l, code == 0) {
        say(&why);
        return self::code(if code == 0 { EX_FAILED } else { code });
    }
    Some(ExitCode::from(code))
}

fn bootstrap(args: &[String]) -> Option<ExitCode> {
    let (target, rest) = args.split_first()?;
    let (mut preseed, mut tag) = (None, crate::tag());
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
            ExitCode::from(EX_FAILED)
        }
    })
}

fn bootstrap_run(target: &str, tag: &str, preseed: Option<&Path>) -> Result<ExitCode, String> {
    settings::clear_left(staging_pid, &mut say);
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
    let arch = provision::layout::arch(&String::from_utf8_lossy(&uname.stdout))?;
    let (dir, _held) = staging_dir()?;
    let done = (|| {
        say(&format!("download {tag} for {arch}"));
        industry_host::download(&r, tag, arch, &dir)?;
        let [tarball, _, sig] = provision::layout::files(tag, arch);
        let data = std::fs::read(dir.join(&tarball)).map_err(|e| e.to_string())?;
        let signature = std::fs::read_to_string(dir.join(&sig)).map_err(|e| e.to_string())?;
        industry_host::verify(&data, &signature, tag, &tarball)?;
        say(&format!("{tarball}: the signature holds"));
        let programs = industry_host::bootstrap_programs(tag, arch, &dir, &crate::tag())?;
        run_steps(
            &r,
            &industry_host::bootstrap_install_steps(target, tag, arch, &dir, &programs, preseed),
            &mut say,
        )
    })();
    let _ = std::fs::remove_dir_all(&dir);
    done?;
    let status = std::process::Command::new("ssh")
        .args(industry_host::init_command(
            target,
            preseed.map(|_| industry_host::remote_preseed()),
        ))
        .status()
        .map_err(|e| format!("ssh: {e}"))?;
    Ok(ExitCode::from(
        u8::try_from(status.code().unwrap_or(1)).unwrap_or(1),
    ))
}

/// A new folder of this user's alone under the temporary directory, for
/// bootstrap's downloads. Made with mkdir, never reused: a name someone else
/// made first, a symlink among them, is passed over, so no download is
/// written through it.
fn staging_dir() -> Result<(PathBuf, Option<std::fs::File>), String> {
    let base = std::env::temp_dir();
    for _ in 0..16 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let dir = base.join(format!("{STAGING}{}-{nanos:09}", std::process::id()));
        match own_folder(&dir) {
            Ok(held) => return Ok((dir, held)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Err(format!(
        "{}: no new folder for the download",
        base.display()
    ))
}
/// `industry upgrade [--version TAG] [--force] [--project NAME]`: the
/// project is `[backend] project`, with the flag over it for this run, so
/// the gate's question about the concierge's container and the run's port
/// ask that project's machines. A value that is not a name stops the
/// command before it asks anything.
fn upgrade(args: &[String]) -> Option<ExitCode> {
    let (wanted, force, project, from) = parse_upgrade_args(args)?;
    if from.is_some() && (wanted.is_some() || force) {
        return None;
    }
    if let Err(e) = crate::check_project(project.as_deref()) {
        say(&e);
        return code(EX_USAGE);
    }
    if let Err(c) = root() {
        return Some(c);
    }
    // The settings are read before the host is asked, as in doctor: the
    // concierge gate must see the same project the machines live in, or a
    // container in the named project reads absent and the gate lets the
    // upgrade through.
    let l = host();
    // Settings of this host that do not read: upgrade::run says so with
    // its own words; the gate asks no project it cannot know. Root's copy
    // goes once the project is read.
    let want = {
        let loaded = host_settings(&l).ok().flatten();
        want_project(project.as_deref(), loaded.as_ref().map(|l| &l.settings))
    };
    if let Some(from) = from {
        return Some(upgrade_continued(&OnProject::new(want), &l, &from));
    }
    upgrade_gated(&OnProject::new(want), wanted.as_deref(), force)
}

/// `industry upgrade --continue FROM`: this program, unpacked by the
/// upgrade of a release that cannot read the settings, finishes it
/// ([`upgrade::carry_on`]), which refuses it anywhere but that upgrade's
/// work folder.
fn upgrade_continued<R: HostRunner>(r: &R, l: &Layout, from: &str) -> ExitCode {
    let done = std::env::current_exe()
        .map_err(|e| format!("this program's own path: {e}; nothing was changed"))
        .and_then(|exe| upgrade::carry_on(r, l, &exe, &crate::tag(), from, &mut say));
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            e.lines().for_each(say);
            ExitCode::from(EX_FAILED)
        }
    }
}

/// The arguments of `industry upgrade`: Some with the tag, the force, the
/// `--project` of the run and the version of `--continue`, None for
/// anything else, which is the usage.
type UpgradeArgs = (Option<String>, bool, Option<String>, Option<String>);

fn parse_upgrade_args(args: &[String]) -> Option<UpgradeArgs> {
    let (mut wanted, mut force, mut project, mut from) = (None, false, None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--version" => wanted = Some(it.next()?.clone()),
            "--force" => force = true,
            "--project" => project = Some(it.next()?.clone()),
            upgrade::CONTINUE => from = Some(it.next()?.clone()),
            _ => return None,
        }
    }
    Some((wanted, force, project, from))
}

/// `industry upgrade` after its argument parsing and the root check: the
/// concierge gate first, then [`upgrade::run`]. The runner is a parameter,
/// public for the wiring test, which shows the gate refusing before the
/// run asks the host anything.
pub fn upgrade_gated<R: HostRunner>(r: &R, wanted: Option<&str>, force: bool) -> Option<ExitCode> {
    match upgrade::container_left(r) {
        Ok(Some(e)) | Err(e) => {
            say(&e);
            return code(78);
        }
        Ok(None) => {}
    }
    let verify = |dir: &Path, tag: &str, arch: &str| {
        let [tarball, _, sig] = provision::layout::files(tag, arch);
        let data = std::fs::read(dir.join(&tarball)).map_err(|e| e.to_string())?;
        let signature = std::fs::read_to_string(dir.join(&sig)).map_err(|e| e.to_string())?;
        industry_host::verify(&data, &signature, tag, &tarball)
    };
    match upgrade::run(
        r,
        &Layout::system(),
        crate::version(),
        wanted,
        force,
        verify,
        &mut say,
    ) {
        Ok(()) => Some(ExitCode::SUCCESS),
        Err(e) => {
            e.lines().for_each(say);
            Some(ExitCode::from(EX_FAILED))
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
        "doctor" => doctor(rest),
        "secrets" => secrets(rest),
        "developer" => developer(rest),
        "github" => github(rest),
        "settings" if rest.first().map(String::as_str) == Some("check") => {
            check_settings(&rest[1..])
        }
        "settings" if rest.first().map(String::as_str) == Some("finish-pull") => {
            finish_pull(&rest[1..])
        }
        "settings" if rest.first().map(String::as_str) == Some("pull") => pull(&rest[1..]),
        "factory" => return factory(rest),
        "workshop" => return workshop(rest),
        "read" if rest == ["leave"] => Some(read_leave()),
        "read" => read(rest),
        "wizard" if rest.first().map(String::as_str) == Some("create") => {
            return Some(wizard_removed());
        }
        "remanufacture" => return Some(remanufacture_removed()),
        "annex" => return annex(rest),
        "version" if rest.is_empty() => {
            println!("{}", crate::tag());
            Some(ExitCode::SUCCESS)
        }
        "fleet" => return Some(fleet_nothing(rest)),
        _ => return None,
    };
    // A command of the host's with arguments it does not take.
    done.or_else(|| {
        eprintln!("usage:\n{USAGE}");
        Some(ExitCode::from(EX_USAGE))
    })
}

/// The commands of the host that load its settings, run as root runs them:
/// the host in a folder of the test's, whose owner stands in for root, so
/// the settings are loaded as root loads them ([`provision::layout::load_settings`]).
/// The checkout holds its factories as a link to a folder outside it, which
/// root must not read: each stops on the link's path. A command that loaded
/// the checkout itself would find no industry.toml there and say so
/// instead.
#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::annex_example::annex_settings;
    use std::cell::RefCell;

    thread_local! {
        static HOST: RefCell<Option<Layout>> = const { RefCell::new(None) };
        static SAID: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn host() -> Option<Layout> {
        HOST.with(|h| h.borrow().clone())
    }

    pub(super) fn said(line: &str) {
        SAID.with(|s| s.borrow_mut().push(line.to_owned()));
    }

    /// What `work` says, for `look`.
    pub(in crate::host) fn said_by(work: impl FnOnce(), look: impl FnOnce(&[String])) {
        SAID.with(|s| s.borrow_mut().clear());
        work();
        look(&SAID.with(|s| std::mem::take(&mut *s.borrow_mut())));
    }

    const LINK: &str = "factories is a symbolic link";

    /// The removed wizard's command answers that it was removed, and fails,
    /// with the 2.0 flags or without them. Deprecated: for removal in v3.0.
    #[test]
    fn wizard_create_says_the_wizard_was_removed_and_fails() {
        for args in [
            &["wizard", "create"][..],
            &["wizard", "create", "--repo", "r", "--secrets", "s"],
        ] {
            let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
            SAID.with(|s| s.borrow_mut().clear());
            let code = main(&args);
            let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
            assert_eq!(
                format!("{code:?}"),
                format!("{:?}", Some(ExitCode::from(EX_FAILED))),
                "{args:?}"
            );
            assert_eq!(said, [WIZARD_REMOVED], "{args:?}");
        }
        assert!(WIZARD_REMOVED.contains("removed in industry 2.1"));
    }

    /// The removed remanufacture answers in one line that it was removed,
    /// and fails, with 2.2's words, with others or with none. Deprecated:
    /// for removal in v3.0.
    #[test]
    fn remanufacture_says_it_was_removed_and_fails() {
        for args in [
            &["remanufacture"][..],
            &["remanufacture", "count", "a", "--repo", "r", "--clone", "c"],
            &["remanufacture", "sent", "a", "m", "1", "--state", "s"],
            &["remanufacture", "anything", "--else"],
        ] {
            let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
            SAID.with(|s| s.borrow_mut().clear());
            let code = main(&args);
            let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
            assert_eq!(
                format!("{code:?}"),
                format!("{:?}", Some(ExitCode::from(EX_FAILED))),
                "{args:?}"
            );
            assert_eq!(said, [REMANUFACTURE_REMOVED], "{args:?}");
        }
        assert!(REMANUFACTURE_REMOVED.contains("removed in industry 2.3"));
        assert!(!REMANUFACTURE_REMOVED.contains('\n'), "one line");
    }

    /// `run` on the host as root sees it, init's answers kept, and what it
    /// said.
    fn on_linked_host<T>(run: impl FnOnce(&Layout) -> T) -> (T, Vec<String>) {
        let root = testing::TestDir::new("industry-host-root-load");
        let l = Layout::under(&root);
        let repo = l.settings();
        std::fs::create_dir_all(&repo).unwrap();
        let outside = root.join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("factories")).unwrap();
        provision::layout::save(
            &l,
            &provision::layout::Answers {
                settings_url: "git@github.com:example-org/settings.git".to_owned(),
                settings_dir: None,
                names: None,
            },
        )
        .unwrap();
        HOST.with(|h| *h.borrow_mut() = Some(l.clone()));
        SAID.with(|s| s.borrow_mut().clear());
        let got = run(&l);
        HOST.with(|h| *h.borrow_mut() = None);
        (got, SAID.with(|s| std::mem::take(&mut *s.borrow_mut())))
    }

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    fn stopped_on_the_link(code: Option<ExitCode>, said: &[String]) {
        assert_eq!(
            format!("{code:?}"),
            format!("{:?}", Some(ExitCode::from(EX_CONFIG))),
            "{said:#?}"
        );
        assert!(said.iter().any(|l| l.contains(LINK)), "{said:#?}");
    }

    /// Each order on the factories' reads loads the settings as root does, and one
    /// that is none is the usage.
    #[test]
    fn the_orders_on_the_reads_load_the_settings_as_root() {
        for words in [
            &["on", "acme-web"][..],
            &["first", "acme-web"],
            &["learn", "acme-web"],
            &["keys", "acme-web"],
            &["confirm"],
            &["pass"],
        ] {
            let line = [&["read"][..], words].concat();
            let (code, said) = on_linked_host(|_| main(&args(&line)));
            stopped_on_the_link(code, &said);
        }
        for words in [&["read"][..], &["read", "on"], &["read", "confirm", "x"]] {
            let (code, _) = on_linked_host(|_| main(&args(words)));
            let usage = Some(ExitCode::from(EX_USAGE));
            assert_eq!(format!("{code:?}"), format!("{usage:?}"), "{words:?}");
        }
    }

    /// The example's settings on the host `l`.
    fn example(l: &Layout) -> PathBuf {
        let repo = l.settings();
        for from in ["", "factories/acme-web"] {
            std::fs::create_dir_all(repo.join(from)).unwrap();
            let example = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../example")
                .join(from);
            for e in std::fs::read_dir(example).unwrap().map(Result::unwrap) {
                if e.file_type().unwrap().is_file() {
                    std::fs::copy(e.path(), repo.join(from).join(e.file_name())).unwrap();
                }
            }
        }
        testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
        repo
    }

    /// The settings refuse a name, not the lock: 78 with the sentence of the
    /// work, said by the work itself wherever systemd takes the name. Settings
    /// that name no such factory make no lock file. Root refuses a link that
    /// the work, as industry's user, reads past: the work finds its lock then
    /// (tehas-app/tehas-industry#3322).
    #[test]
    fn a_lock_is_made_for_every_factory_the_work_may_find() {
        for loads in [true, false] {
            let root = testing::TestDir::new("industry-lock-place");
            let l = Layout::under(&root);
            let repo = example(&l);
            if !loads {
                std::os::unix::fs::symlink("models.json", repo.join("CLAUDE.md")).unwrap();
                // Read as they are, as by any user but root.
                let work = provision::layout::load_settings(&Layout::system(), &repo);
                assert!(work.is_ok(), "the work reads them");
            }
            assert_eq!(provision::layout::load_settings(&l, &repo).is_ok(), loads);
            for op in ["create", "upgrade", "drain", "undrain"] {
                for name in ["../x", "", "other", "Not_A_Name", "--tag", "acme-web"] {
                    SAID.with(|s| s.borrow_mut().clear());
                    let got = factory_place(&l, &repo, &args(&[op, name]));
                    let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
                    let at = format!("{op} {name:?}, loads {loads}: {said:?}");
                    let none = format!("no factory ../x in {}/factories", repo.display());
                    let (code, line) = match name {
                        "../x" => (Err(EX_CONFIG), vec![none]),
                        _ => (Ok(()), Vec::new()),
                    };
                    assert_eq!((got, said), (code, line), "{at}");
                    let made = name == "acme-web" || (!loads && name == "other");
                    assert_eq!(l.factory_lock(name).exists(), made, "{at}");
                }
                std::fs::remove_dir_all(l.factory_lock("x").parent().unwrap()).unwrap();
            }
        }
    }

    /// The whole command, from its words to its end, with a program in the
    /// place of `systemd-run`: this test runs itself as the command, on a
    /// runtime as `main` is, and says the code. It names its unit, gives it
    /// the time to end, and ends as the unit did.
    #[tokio::test]
    async fn a_factory_command_ends_as_its_unit_did() {
        const AT: &str = "COMMAND_AT";
        if let Some(at) = std::env::var_os(AT) {
            HOST.with(|h| *h.borrow_mut() = Some(Layout::under(Path::new(&at))));
            eprintln!("{:?}", main(&args(&["factory", "create", "acme-web"])));
            return;
        }
        let root = testing::TestDir::new("industry-command");
        let l = Layout::under(&root);
        example(&l);
        provision::layout::save(
            &l,
            &provision::layout::Answers {
                settings_url: "git@github.com:example-org/settings.git".to_owned(),
                settings_dir: None,
                names: None,
            },
        )
        .unwrap();
        let (bin, asked) = (root.join("bin"), root.join("asked"));
        std::fs::create_dir_all(&bin).unwrap();
        for (ends, code) in [(0, 0), (75, 75), (78, 78), (143, 1)] {
            let program = bin.join("systemd-run");
            let script = format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nexit {ends}\n",
                asked.display()
            );
            std::fs::write(&program, script).unwrap();
            let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
            std::fs::set_permissions(&program, mode).unwrap();
            let me = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--nocapture"])
                .arg("host::cli::tests::a_factory_command_ends_as_its_unit_did")
                .env(AT, root.path())
                .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let unit = format!(
                "--unit=industry-factory-create-acme-web-{}.service",
                me.id()
            );
            let ran = me.wait_with_output().unwrap();
            let err = String::from_utf8_lossy(&ran.stderr);
            assert!(ran.status.success(), "{ends}: {err}");
            let ended = format!("{:?}", Some(ExitCode::from(code)));
            assert!(err.contains(&ended), "{ends}: {ended}: {err}");
            assert_eq!(err.contains("stopped by a signal"), ends == 143, "{err}");
            let words = std::fs::read_to_string(&asked).unwrap();
            for word in [&unit, "--property=TimeoutStopSec=15min", "--wait"] {
                assert!(words.lines().any(|w| w == word), "{word}: {words}");
            }
            assert!(l.factory_lock("acme-web").exists());
        }
    }

    /// A key that changes between the start of the command's unit and its end is
    /// named after the unit's own words, and the code stays the unit's. Where the
    /// client was killed the unit goes on, and nothing is said of a key yet. Where
    /// the secrets do not read before, the unit runs all the same.
    #[test]
    fn a_key_changed_while_its_unit_runs_is_named() {
        const AT: &str = "CHANGED_AT";
        if let Some(at) = std::env::var_os(AT) {
            HOST.with(|h| *h.borrow_mut() = Some(Layout::under(Path::new(&at))));
            eprintln!("{:?}", main(&args(&["factory", "upgrade", "acme-web"])));
            return;
        }
        // An interrupt, and the unit asked to end puts back what it pushed.
        let cut = "kill -INT $PPID; n=0; until [ -e stop ] || [ $n -ge 200 ]; do n=$((n+1)); \
                   sleep 0.05; done; exit 143";
        let changed = Some("changed while this ran: GH_X");
        let unseen = Some("could not see whether a key changed while this ran: cannot decrypt");
        for (reads, ends, code, tells) in [
            (true, "exit 0", 0, changed),
            (true, "exit 75", 75, changed),
            (true, cut, 1, changed),
            (true, "kill -9 $$", 1, None),
            (false, "exit 0", 0, unseen),
            (false, "exit 75", 75, unseen),
        ] {
            let root = testing::TestDir::new("industry-changed");
            let l = Layout::under(&root);
            example(&l);
            let asked = provision::layout::Answers {
                settings_url: "git@github.com:example-org/settings.git".to_owned(),
                settings_dir: None,
                names: None,
            };
            provision::layout::save(&l, &asked).unwrap();
            std::fs::create_dir_all(l.credstore()).unwrap();
            let layer = l.credstore().join("industry.env");
            std::fs::write(&layer, "GH_X=value-0\n").unwrap();
            if reads {
                std::fs::write(root.join("reads"), "").unwrap();
            }
            let bin = root.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let stops = creds::stop_unit("").get_program().to_owned();
            for (name, does) in [
                (stops.to_str().unwrap(), "echo > stop".to_owned()),
                (
                    "systemd-run",
                    format!(
                        "echo GH_X=value-1 > '{}'\necho > reads\necho the words of the unit >&2\n{ends}",
                        layer.display()
                    ),
                ),
                // `decrypt FILE -`, of a file that is not sealed.
                ("systemd-creds", "[ -e reads ] && cat \"$2\"".to_owned()),
            ] {
                let script = format!("#!/bin/sh\ncd '{}'\n{does}\n", root.display());
                std::fs::write(bin.join(name), script).unwrap();
                let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
                std::fs::set_permissions(bin.join(name), mode).unwrap();
            }
            let ran = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--nocapture"])
                .arg("host::cli::tests::a_key_changed_while_its_unit_runs_is_named")
                .env(AT, root.path())
                .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
                .output()
                .unwrap();
            let err = String::from_utf8_lossy(&ran.stderr);
            let ended = format!("{:?}", Some(ExitCode::from(code)));
            assert!(err.contains(&ended), "{ends}: {ended}: {err}");
            let named = tells.map(|says| err.find(says).expect(says));
            assert!(tells.is_some() || !err.contains("while this ran"), "{err}");
            let words = err.find("the words of the unit").unwrap();
            assert!(named.is_none_or(|at| words < at), "{ends}: {err}");
            assert!(!err.contains("value-"), "{ends}: {err}");
        }
    }

    /// An interrupt on a terminal that is lost with it still ends the work,
    /// though the command can say nothing any more. As above, this test runs
    /// itself as the command, on a terminal that it then takes away.
    #[tokio::test]
    async fn an_interrupt_ends_the_work_though_the_terminal_is_gone() {
        const AT: &str = "INTERRUPTED_AT";
        if let Some(at) = std::env::var_os(AT) {
            HOST.with(|h| *h.borrow_mut() = Some(Layout::under(Path::new(&at))));
            let code = main(&args(&["factory", "create", "acme-web"]));
            std::fs::write(Path::new(&at).join("ended"), format!("{code:?}")).unwrap();
            return;
        }
        let root = testing::TestDir::new("industry-interrupted");
        let l = Layout::under(&root);
        example(&l);
        let asked = provision::layout::Answers {
            settings_url: "git@github.com:example-org/settings.git".to_owned(),
            settings_dir: None,
            names: None,
        };
        provision::layout::save(&l, &asked).unwrap();
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let wait =
            "await() { n=0; until [ -e $1 ] || [ $n -ge 200 ]; do n=$((n+1)); sleep 0.05; done; }";
        let stops = creds::stop_unit("").get_program().to_owned();
        let stops = stops.into_string().unwrap();
        for (name, does) in [
            (
                "systemd-run",
                "await gone; kill -INT $PPID; kill -HUP $PPID; await stop; exit 143",
            ),
            (&stops, "echo \"$*\" > stop"),
        ] {
            let script = format!("#!/bin/sh\ncd '{}'\n{wait}\n{does}\n", root.display());
            std::fs::write(bin.join(name), script).unwrap();
            let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
            std::fs::set_permissions(bin.join(name), mode).unwrap();
        }
        let (mut seen, to) = testing::terminal();
        let mut me = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .arg("host::cli::tests::an_interrupt_ends_the_work_though_the_terminal_is_gone")
            .env(AT, root.path())
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .stdin(std::process::Stdio::null())
            .stdout(to.try_clone().unwrap())
            .stderr(to)
            .spawn()
            .unwrap();
        seen.read_exact(&mut [0]).unwrap();
        drop(seen);
        std::fs::write(root.join("gone"), "").unwrap();
        // How the test's own frame ends without its terminal is not asked.
        let _ = me.wait().unwrap();
        let stopped = std::fs::read_to_string(root.join("stop")).expect("asked to end");
        let unit = format!("industry-factory-create-acme-web-{}.service", me.id());
        assert!(
            stopped.starts_with("stop ") && stopped.contains(&unit),
            "{stopped}"
        );
        let ended = std::fs::read_to_string(root.join("ended")).expect("it ends in order");
        assert_eq!(ended, format!("{:?}", Some(ExitCode::from(EX_FAILED))));
    }

    #[test]
    fn github_check_loads_the_settings_as_root() {
        let (code, said) = on_linked_host(|_| github(&args(&["check"])));
        stopped_on_the_link(code, &said);
    }

    #[test]
    fn github_setup_loads_the_settings_as_root() {
        let (code, said) = on_linked_host(|_| github(&args(&["setup"])));
        stopped_on_the_link(code, &said);
    }

    /// A line to copy whole has nothing before it; every other has the name.
    #[test]
    fn a_line_to_copy_has_no_prefix() {
        let copied = format!("{}curl)", creds::TO_COPY);
        for line in [&*copied, "data:text/html;base64,PGh0"] {
            assert_eq!(prefix(line), "");
        }
        for line in ["the key", " (read -rs KEY && x)", ""] {
            assert_eq!(prefix(line), "industry: ");
        }
    }

    #[test]
    fn developer_key_loads_the_settings_as_root() {
        let (code, said) = on_linked_host(|_| developer(&args(&["key", "ada"])));
        stopped_on_the_link(code, &said);
    }

    /// `secrets unset` takes names or one line by its number, not both, and
    /// what stands where the number should is not repeated.
    #[test]
    fn secrets_unset_takes_names_or_one_line_by_its_number() {
        for bad in [
            &["unset"][..],
            &["unset", "--line"],
            &["unset", "--line", "c2VjcmV0"],
            &["unset", "--line", "2", "GH_X"],
            &["unset", "--line", "2", "--line", "3"],
            &["list", "--line", "2"],
            &["set", "--line", "2"],
            &["renew"],
            &["renew", "acme-web", "acme-api"],
            &["renew", "acme-web", "--factory", "acme-web"],
        ] {
            let (code, said) = on_linked_host(|_| secrets(&args(bad)));
            assert!(code.is_none(), "{bad:?}");
            assert!(said.is_empty(), "{bad:?}: {said:?}");
        }
    }

    /// doctor, the upgrade's look at the project and init's look at the
    /// skills repositories go on, each in its own words, when the settings
    /// do not load; what they load is this.
    #[test]
    fn the_host_settings_of_doctor_upgrade_and_init_load_as_root() {
        let (got, _) = on_linked_host(host_settings);
        let e = got.expect_err("loaded through the link");
        assert!(e.contains(LINK), "{e}");
    }

    /// A host the preflight finds nothing against.
    fn facts() -> preflight::Facts {
        preflight::Facts {
            kernel: (6, 18),
            systemd: 257,
            cgroup2: true,
            apt: true,
            lxd: false,
            incus: Some((7, 7)),
            docker: false,
            ufw: false,
            firewalld: false,
            nets: Vec::new(),
            project: None,
        }
    }

    /// The doctor names an upgrade to this release that was cut, and fails
    /// for it, though the settings do not load.
    #[test]
    fn doctor_names_an_upgrade_that_did_not_finish() {
        let (code, said) = on_linked_host(|l| {
            let new = l.upgrade().join("release/new");
            let bin = new
                .join(provision::layout::top_folder(&crate::tag()))
                .join("bin");
            for (dir, gateway) in [(&bin, "new"), (&l.bin(), "old")] {
                std::fs::create_dir_all(dir).unwrap();
                std::fs::write(dir.join("industry"), "new").unwrap();
                std::fs::write(dir.join("industry-gateway"), gateway).unwrap();
            }
            std::fs::write(l.bin().join("industry-gateway.prev"), "old").unwrap();
            doctor_run(None, |_| Ok(facts()))
        });
        assert_eq!(code, ExitCode::from(EX_FAILED), "{said:#?}");
        let named = |e: &String| e.contains("did not finish") && e.contains("industry-gateway");
        assert!(said.iter().any(named), "{said:#?}");
    }

    /// The doctor says what settings that do not load leave the workshop,
    /// beside why they do not load, on a host whose gateway has a row of it.
    #[test]
    fn doctor_says_what_unread_settings_leave_the_workshop() {
        let facts = facts();
        let (code, said) = on_linked_host(|l| {
            let file = provision::rows_file(l);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let rows = provision::RowsDoc {
                listener: provision::Listener {
                    name: "192.0.2.1".to_owned(),
                    port: 8481,
                    addresses: Vec::new(),
                    spki: Vec::new(),
                },
                also: Vec::new(),
                rows: vec![provision::RowEntry {
                    id: "0123abcd".to_owned(),
                    place: "workshop".to_owned(),
                    repository: "example-org/acme-web".to_owned(),
                    spki: vec!["a".repeat(64)],
                }],
                factories: Vec::new(),
            };
            std::fs::write(file, provision::render_rows(&rows)).unwrap();
            doctor_run(None, |_| Ok(facts))
        });
        assert_eq!(code, ExitCode::from(EX_FAILED), "{said:#?}");
        assert!(said.iter().any(|e| e.contains(LINK)), "{said:#?}");
        let held = "nothing else: the settings do not load. Put it right there";
        assert!(said.iter().any(|e| e.contains(held)), "{said:#?}");
    }

    /// The check on a copy of Obeya's settings: Obeya registered with its
    /// release pinned to `v1.1.0`, one `[[plugin]]` entry per name of
    /// `plugins`, and a kept vouched set of that tag under the host's
    /// releases, vouching for `embedded`. The check's folder holds the
    /// copy it judges, as the command puts it there. With `tampered` the
    /// kept set is bytes that do not read as a set. Returns what the check
    /// stopped with and what it said (#2527 A3).
    fn check_with(
        plugins: &[&str],
        embedded: &[&str],
        tampered: bool,
    ) -> (Option<ExitCode>, Vec<String>) {
        let root = testing::TestDir::new("industry-check-plugin");
        let l = Layout::under(&root);
        let given = annex_settings(root.join("given"), plugins);
        let at = l.annex_releases(settings::view::annex::NAME).join("v1.1.0");
        std::fs::create_dir_all(&at).unwrap();
        let kept: Vec<String> = embedded
            .iter()
            .enumerate()
            .map(|(i, n)| {
                format!(
                    "{{\"name\":\"{n}\",\"repo_id\":\"r\",\"commit\":\"{}\",\"package_sha256\":\"{}\"}}",
                    "0".repeat(40),
                    format!("{:02x}", i + 1).repeat(32)
                )
            })
            .collect();
        std::fs::write(
            at.join("vouched.json"),
            format!(
                "{{\"annex\":\"{}\",\"tag\":\"v1.1.0\",\"annex_release\":\"1.1\",\"key_sha256\":\"{}\",\"plugins\":[{}]}}",
                settings::view::annex::NAME,
                "a".repeat(64),
                kept.join(",")
            ),
        )
        .unwrap();
        if tampered {
            std::fs::write(at.join("vouched.json"), "{").unwrap();
        }
        let dir = root.join("copy");
        let secrets = root.join("secrets");
        std::fs::create_dir_all(&secrets).unwrap();
        HOST.with(|h| *h.borrow_mut() = Some(l));
        SAID.with(|s| s.borrow_mut().clear());
        let code = check_rewritten(&given, &dir, Some(&secrets));
        HOST.with(|h| *h.borrow_mut() = None);
        (code, SAID.with(|s| std::mem::take(&mut *s.borrow_mut())))
    }

    /// The settings check refuses a `[[plugin]]` entry naming a plugin the
    /// kept set of a registered annex's pinned release embeds, with the
    /// one sentence, and stops with 78 like every settings refusal; an
    /// entry naming nothing embedded passes the guard and is never said
    /// in that sentence (#2527 A3, the trust guard).
    #[test]
    fn the_check_refuses_an_entry_naming_an_embedded_plugin() {
        let (code, said) = check_with(&["board", "roomy"], &["room", "board"], false);
        assert_eq!(
            format!("{code:?}"),
            format!("{:?}", Some(ExitCode::from(EX_CONFIG))),
            "{said:#?}"
        );
        assert!(
            said.iter()
                .any(|l| l == "board comes with annex obeya; it has no entry of its own"),
            "{said:#?}"
        );
        assert!(
            !said.iter().any(|l| l.contains("roomy comes with")),
            "an entry naming nothing embedded was refused: {said:#?}"
        );
        let (code, said) = check_with(&["roomy"], &["room"], false);
        assert!(
            !said.iter().any(|l| l.contains("comes with annex")),
            "an entry naming nothing embedded was refused: {said:#?}"
        );
        assert_eq!(
            format!("{code:?}"),
            format!("{:?}", Some(ExitCode::SUCCESS)),
            "the good list did not pass the check: {said:#?}"
        );
        assert!(
            said.iter().any(|l| l == "the settings are good"),
            "{said:#?}"
        );
    }

    /// An annex is registered and there is no `[gateway]`: nobody would reach the
    /// annex, which the check refuses.
    #[test]
    fn annexes_that_nobody_would_reach_are_said() {
        let root = testing::TestDir::new("industry-check-unreached");
        let given = annex_settings(root.join("given"), &[]);
        let loaded = provision::layout::load_settings(&Layout::under(&root), &given);
        let s = loaded.unwrap().settings;
        assert_eq!(annexes_unreached(&s), None);
        let at = |listen: Option<&str>| {
            let mut s = s.clone();
            match (listen, s.gateway.as_mut()) {
                (Some(at), Some(g)) => g.listen = at.parse().unwrap(),
                _ => s.gateway = None,
            }
            s
        };
        let named = format!("annex {:?}", settings::view::annex::NAME);
        for (listen, why) in [
            (None, "no [gateway]"),
            (Some("[2001:db8::1]:8480"), "must be an IPv4 address"),
            (
                Some("127.0.0.1:8480"),
                "127.0.0.1 is no address of a bridge",
            ),
            (Some("0.0.0.0:8480"), "0.0.0.0 is no address of a bridge"),
        ] {
            let s = at(listen);
            let said = annexes_unreached(&s).unwrap();
            assert!(said.contains(&named) && said.contains(why), "{said}");
            assert!(!said.contains("workshop sender"), "{said}");
        }
    }

    /// The whole check stops on it with 78 and says it, and so does the verb. The
    /// same settings with a bridge pass.
    #[test]
    fn the_check_stops_on_an_annex_that_nobody_would_reach() {
        for (listen, code, says) in [
            ("127.0.0.1", EX_CONFIG, "nobody would reach annex "),
            ("192.0.2.1", 0, "the settings are good"),
        ] {
            let root = testing::TestDir::new("industry-check-reach");
            let given = annex_settings(root.join("given"), &[]);
            let toml = given.join(Path::new("industry").with_extension("toml"));
            let text = std::fs::read_to_string(&toml).unwrap();
            let at = format!("listen = \"{listen}:8480\"");
            let text = text.replace("listen = \"192.0.2.1:8480\"", &at);
            std::fs::write(&toml, text).unwrap();
            let (dir, secrets) = (root.join("copy"), root.join("secrets"));
            std::fs::create_dir_all(&secrets).unwrap();
            let l = Layout::under(&root);
            let is = |check: &dyn Fn() -> Option<ExitCode>| {
                HOST.with(|h| *h.borrow_mut() = Some(l.clone()));
                SAID.with(|s| s.borrow_mut().clear());
                let got = check();
                HOST.with(|h| *h.borrow_mut() = None);
                let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
                let want = Some(ExitCode::from(code));
                assert_eq!(format!("{got:?}"), format!("{want:?}"), "{said:#?}");
                assert!(said.iter().any(|l| l.contains(says)), "{said:#?}");
            };
            is(&|| check_rewritten(&given, &dir, Some(&secrets)));
            let user = "Uid:\t1000\t1000\t1000\t1000\n";
            is(&|| check_settings_on(user, &l, &given, Some(&secrets)));
        }
    }

    /// The same of a sender alone; with neither there is nobody to come, and
    /// with no workshop nobody to answer.
    #[test]
    fn senders_that_nobody_would_reach_are_said_too() {
        let root = testing::TestDir::new("industry-check-senders");
        let given = annex_settings(root.join("given"), &[]);
        let toml = given.join(Path::new("industry").with_extension("toml"));
        let text = std::fs::read_to_string(&toml).unwrap();
        let (text, _) = text.split_once("\n[annex.obeya]").unwrap();
        let text = text.replace("annexes = [\"obeya\"]\n", "");
        std::fs::write(&toml, text).unwrap();
        let loaded = provision::layout::load_settings(&Layout::under(&root), &given);
        let mut s = loaded.unwrap().settings;
        s.gateway = None;
        assert_eq!(annexes_unreached(&s), None);
        let factories = vec!["acme-web".to_owned()];
        let senders = &mut s.workshop.as_mut().unwrap().senders;
        senders.insert("work-session".into(), settings::Sender { factories });
        let said = annexes_unreached(&s).unwrap();
        assert!(
            said.contains("reach workshop sender \"work-session\": "),
            "{said}"
        );
        s.workshop = None;
        assert_eq!(annexes_unreached(&s), None);
    }

    /// A kept set that does not read refuses the check only when the list
    /// has an entry the set cannot rule out: with no `[[plugin]]` entry
    /// the check passes, and the fault stays in the status
    /// (`plugins_fault`); with one, the check stops with 78 and names the
    /// annex and why its set does not read (#2527 A3).
    #[test]
    fn a_kept_set_that_does_not_read_refuses_only_a_listed_entry() {
        let (code, said) = check_with(&[], &["room"], true);
        assert_eq!(
            format!("{code:?}"),
            format!("{:?}", Some(ExitCode::SUCCESS)),
            "an empty list was refused on a set that does not read: {said:#?}"
        );
        assert!(
            said.iter().any(|l| l == "the settings are good"),
            "{said:#?}"
        );
        let (code, said) = check_with(&["roomy"], &["room"], true);
        assert_eq!(
            format!("{code:?}"),
            format!("{:?}", Some(ExitCode::from(EX_CONFIG))),
            "{said:#?}"
        );
        assert!(
            said.iter().any(
                |l| l.starts_with("obeya: the kept vouched set does not read: ")
                    && l.contains("vouched.json")
            ),
            "{said:#?}"
        );
    }

    /// Not a law: the processes that the next law runs. `keep` makes the
    /// folder of a bootstrap's downloads and waits, and `next` is the next
    /// bootstrap. It does nothing in a run of the tests.
    #[test]
    fn helper_keeps_a_bootstrap_s_folder_or_is_the_next_bootstrap() {
        use std::io::Write;
        match std::env::var("INDUSTRY_BOOTSTRAP_HELPER").as_deref() {
            Ok("keep") => {
                let (dir, _held) = staging_dir().unwrap();
                std::fs::write(dir.join("file"), "text").unwrap();
                // Straight to the pipe: the harness captures `println!`.
                let mut out = std::io::stdout().lock();
                writeln!(out, "\nkept {}", dir.display()).unwrap();
                out.flush().unwrap();
                drop(out);
                let _ = std::io::stdin().read_line(&mut String::new());
            }
            Ok("next") => {
                let _ = main(&args(&["bootstrap", "nobody@host.invalid"]));
            }
            _ => {}
        }
    }

    /// The `ssh` of the test answers nothing, so no bootstrap here goes
    /// further than its first question.
    #[test]
    fn a_bootstrap_s_folder_stays_while_its_run_lives_and_goes_once_it_was_killed() {
        use std::io::BufRead;
        use std::process::{Command, Stdio};
        let root = testing::TestDir::new("industry-clear-bootstrap");
        let (tmp, bin) = (root.join("tmp"), root.join("bin"));
        std::fs::create_dir(&tmp).unwrap();
        let ssh = "#!/bin/sh\necho 'no host in this test' >&2\nexit 1\n";
        testing::write_exe(&bin.join("ssh"), ssh);
        let helper = |what: &str| {
            let path = std::env::var("PATH").unwrap_or_default();
            let mut c = Command::new(std::env::current_exe().unwrap());
            c.args([
                "--exact",
                "host::cli::tests::helper_keeps_a_bootstrap_s_folder_or_is_the_next_bootstrap",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("INDUSTRY_BOOTSTRAP_HELPER", what)
            .env("PATH", format!("{}:{path}", bin.display()))
            .env("TMPDIR", &tmp)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
            c
        };
        let next = || {
            let out = helper("next").output().unwrap();
            String::from_utf8_lossy(&out.stderr).into_owned()
        };
        let mut child = helper("keep").spawn().unwrap();
        let kept = std::io::BufReader::new(child.stdout.take().unwrap())
            .lines()
            .find_map(|l| l.unwrap().strip_prefix("kept ").map(PathBuf::from))
            .expect("the helper made its folder");
        let while_it_lives = next();
        let stayed = kept.join("file").exists();
        let locked = settings::hold_folder(&kept).is_none();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(stayed, "the folder of a run that lives was removed");
        assert!(locked, "no lock is on the folder");
        assert!(
            while_it_lives.contains("no host in this test"),
            "{while_it_lives}"
        );
        assert!(
            !while_it_lives.contains("temporary folder"),
            "{while_it_lives}"
        );
        assert!(kept.join("file").exists(), "a killed run leaves its folder");
        let err = next();
        assert!(!kept.exists(), "the folder of a killed run stays: {err}");
        let line = format!(
            "industry: removed from {} the temporary folders that an earlier run left: {}\n",
            tmp.display(),
            kept.file_name().unwrap().to_str().unwrap()
        );
        assert!(err.contains(&line), "no line of the removal: {err}");
        assert!(err.contains("no host in this test"), "{err}");
    }

    #[test]
    fn only_the_names_the_host_s_commands_give_their_folders_are_read_as_ones() {
        assert_eq!(check_pid("industry-settings-check-12"), Some(12));
        for other in [
            "industry-settings-check-",
            "industry-settings-check-+12",
            "industry-settings-check-012",
            "industry-settings-check-12-3",
            "industry-settings-check-12.lock",
            "industry-settings-checks-12",
            "industry-settings.12.3",
            "my-industry-settings-check-12",
        ] {
            assert_eq!(check_pid(other), None, "{other}");
        }
        assert_eq!(staging_pid("industry-bootstrap-12-000000345"), Some(12));
        for other in [
            "industry-bootstrap-12",
            "industry-bootstrap-12-345",
            "industry-bootstrap-12-0000000345",
            "industry-bootstrap-+12-000000345",
            "industry-bootstrap-012-000000345",
            "industry-bootstrap-12-000000345-old",
            "industry-bootstrap-download-12-0",
            "my-industry-bootstrap-12-000000345",
        ] {
            assert_eq!(staging_pid(other), None, "{other}");
        }
    }

    /// The settings check's copy and its lock in a folder of the test's,
    /// as [`check_scratch`] names them in root's: the lock is made and taken
    /// by [`check_lock`] directly, which needs no root (#2357).
    fn check_copy() -> (testing::TestDir, PathBuf, PathBuf) {
        let root = testing::TestDir::new("industry-check-lock");
        let scratch = root.join(format!("industry-settings-check-{}", std::process::id()));
        let lock = root.join(format!(
            "industry-settings-check-{}.lock",
            std::process::id()
        ));
        (root, scratch, lock)
    }

    fn inode(path: &Path) -> u64 {
        use std::os::unix::fs::MetadataExt;
        std::fs::symlink_metadata(path).unwrap().ino()
    }

    #[test]
    fn the_check_makes_and_takes_its_lock_and_takes_it_away_when_done() {
        let (_root, scratch, lock) = check_copy();
        let held = check_lock(&scratch).unwrap_or_else(|e| panic!("{e}"));
        assert!(lock.is_file());
        let other = std::fs::File::open(&lock).unwrap();
        assert!(other.try_lock().is_err(), "the check's lock is not held");
        drop(held);
        assert!(!lock.exists(), "the check's lock is left");
    }

    /// A lock at the check's name that a load's clearing holds is never
    /// taken away: the clearing goes on to clear what is under the name.
    #[test]
    fn the_check_never_takes_away_a_lock_another_command_holds() {
        let (_root, scratch, lock) = check_copy();
        std::fs::write(&lock, "").unwrap();
        let clearing = std::fs::File::open(&lock).unwrap();
        clearing.try_lock().unwrap();
        let before = inode(&lock);
        let e = check_lock(&scratch).map(|_| ()).unwrap_err();
        assert!(e.contains("held by another command"), "{e}");
        assert_eq!(inode(&lock), before, "the held lock was taken away");
        clearing.unlock().unwrap();
    }

    /// A link, a pipe or a folder at the lock's name is no lock: the check
    /// stops at once, says what it found there, and leaves it as it is.
    #[test]
    fn the_check_stops_at_once_on_a_link_a_pipe_or_a_folder_at_its_lock() {
        let (root, scratch, lock) = check_copy();
        let target = root.join("target.lock");
        std::fs::write(&target, "").unwrap();
        type Plant = fn(&Path, &Path);
        let plants: [(&str, Plant); 3] = [
            ("a link", |lock, target| {
                std::os::unix::fs::symlink(target, lock).unwrap()
            }),
            ("a pipe", |lock, _| {
                let made = std::process::Command::new("mkfifo")
                    .arg(lock)
                    .status()
                    .unwrap();
                assert!(made.success());
            }),
            ("a folder", |lock, _| std::fs::create_dir(lock).unwrap()),
        ];
        for (what, plant) in plants {
            plant(&lock, &target);
            let before = inode(&lock);
            let started = std::time::Instant::now();
            let e = check_lock(&scratch).map(|_| ()).unwrap_err();
            let took = started.elapsed();
            assert!(e.contains(&format!("{what} is at")), "{what}: {e}");
            assert!(!e.contains("held by another command"), "{what}: {e}");
            assert!(
                took < std::time::Duration::from_millis(250),
                "{what}: the check waited {took:?}"
            );
            assert_eq!(inode(&lock), before, "{what} was taken away");
            let m = std::fs::symlink_metadata(&lock).unwrap();
            if m.is_dir() {
                std::fs::remove_dir(&lock).unwrap();
            } else {
                std::fs::remove_file(&lock).unwrap();
            }
        }
        assert!(target.is_file(), "the link was followed");
    }

    /// One a check of the same number left, which no command holds, is
    /// taken as it is.
    #[test]
    fn the_check_takes_a_lock_left_at_its_name_that_no_command_holds() {
        let (_root, scratch, lock) = check_copy();
        std::fs::write(&lock, "").unwrap();
        let before = inode(&lock);
        let held = check_lock(&scratch).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(inode(&lock), before, "the lock was made again");
        drop(held);
        assert!(!lock.exists());
    }

    /// The tree at the gate's Obeya fixture, copied whole.
    fn copy_obeya_tree(to: &Path) {
        use testing::copy_tree as copy;
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../settings/tests/fixtures/obeya-from-2.0/on-2.0"),
            to,
        );
    }

    /// A host with its answers kept and its checkout holding the gate's
    /// 2.0 Obeya tree: the tree and the host's layout.
    fn host_with_the_2_0_obeya_tree(name: &str) -> (testing::TestDir, Layout) {
        let root = testing::TestDir::new(name);
        let l = Layout::under(&root);
        provision::layout::save(
            &l,
            &provision::layout::Answers {
                settings_url: "git@github.com:acme/settings.git".to_owned(),
                settings_dir: None,
                names: None,
            },
        )
        .unwrap();
        copy_obeya_tree(&l.settings());
        (root, l)
    }

    /// The command that a plugin's refusal names is run on what a person
    /// has: the tree they gave, or for an upgrade's copy the host's own
    /// settings, in their folder of the checkout.
    #[test]
    fn an_upgrades_copy_stands_for_the_hosts_settings() {
        let root = testing::TestDir::new("industry-settings-judged");
        let l = Layout::under(&root);
        provision::layout::save(
            &l,
            &provision::layout::Answers {
                settings_url: "git@github.com:acme/settings.git".to_owned(),
                settings_dir: Some("ours".to_owned()),
                names: None,
            },
        )
        .unwrap();
        for copy in [
            l.upgrade().join("settings"),
            l.home().join("upgrade-settings"),
        ] {
            assert_eq!(settings_judged(&l, &copy), l.settings().join("ours"));
        }
        for given in [l.settings(), PathBuf::from("clone")] {
            assert_eq!(settings_judged(&l, &given), given);
        }
    }

    /// Every file under `root` with its bytes, so a test can say that
    /// nothing under it was written.
    fn tree_bytes(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap() {
                let e = e.unwrap();
                if e.file_type().unwrap().is_dir() {
                    stack.push(e.path());
                } else {
                    out.push((e.path(), std::fs::read(e.path()).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    /// Every check this release makes of a tree that holds 2.0's names for
    /// Obeya refuses it with 78 and writes nothing: the copy 2.1's own
    /// upgrade makes in root's folder, the copy a released 2.0 program's
    /// upgrade stages in the home folder, the checkout itself, and another
    /// user's run. Each refusal is the load's own sentence, one for each
    /// name in each file, and each points at the deploy guide's section.
    /// This release takes nothing out: the person does, by the guide.
    #[test]
    fn every_check_refuses_the_2_0_obeya_names_and_writes_nothing() {
        let (_root, l) = host_with_the_2_0_obeya_tree("industry-check-obeya-2-0");
        let ours = l.upgrade().join("settings");
        copy_obeya_tree(&ours);
        let staged = l.home().join("upgrade-settings");
        copy_obeya_tree(&staged);
        let before = tree_bytes(&l.settings());
        let root = "Uid:\t0\t0\t0\t0\n";
        let other = "Uid:\t1000\t1000\t1000\t1000\n";
        HOST.with(|h| *h.borrow_mut() = Some(l.clone()));
        let guide = "(deploy/README.md, \"Obeya from 2.0\")";
        for (status, given) in [
            (root, &ours),
            (root, &staged),
            (root, &l.settings()),
            (other, &ours),
        ] {
            SAID.with(|s| s.borrow_mut().clear());
            let code = check_settings_on(status, &l, given, None);
            let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
            let at = given.display();
            assert_eq!(code, Some(ExitCode::from(EX_CONFIG)), "{at}: {said:#?}");
            let name = settings::view::annex::NAME;
            for start in [
                format!("industry.toml: [{name}] is not read since 2.1"),
                format!("industry.toml: [workshop] {name} is not read since 2.1"),
                format!("factories/acme-api/factory.toml: [workshop] {name} is not read since 2.1"),
            ] {
                assert_eq!(
                    said.iter()
                        .filter(|s| s.starts_with(&start) && s.ends_with(guide))
                        .count(),
                    1,
                    "{at}: {start}: {said:#?}"
                );
            }
            assert!(
                !said.iter().any(|s| s == "the settings are good"),
                "{at}: {said:#?}"
            );
            assert_eq!(tree_bytes(&l.settings()), before, "{at}: the check wrote");
        }
        HOST.with(|h| *h.borrow_mut() = None);
        assert!(provision::layout::load_settings(&l, &l.settings()).is_err());
    }

    /// A line of industry.toml that does not parse is said by the check,
    /// root's run for an upgrade and another user's alike, with the
    /// parser's error, which quotes the line: a token on it is hidden,
    /// plain, behind a written line end or behind a colour code, and the
    /// line's number is still said.
    #[test]
    fn the_check_says_a_broken_line_without_its_secret() {
        let sample = redact::secret_samples()
            .into_iter()
            .find(|s| s.shape == redact::Shape::HostToken)
            .expect("the corpus has a host's token");
        let root = "Uid:\t0\t0\t0\t0\n";
        let other = "Uid:\t1000\t1000\t1000\t1000\n";
        let mut shown = Vec::new();
        for before in ["", r"x\n", "\u{1b}[31m"] {
            let dir = testing::TestDir::new("industry-check-broken-line");
            let l = Layout::under(&dir);
            let given = dir.join("given");
            std::fs::create_dir_all(&given).unwrap();
            let broken = format!("[adapter]\napp_id = 1\nnote = {before}{}\n", sample.value);
            let toml = given.join(Path::new("industry").with_extension("toml"));
            std::fs::write(toml, broken).unwrap();
            HOST.with(|h| *h.borrow_mut() = Some(l.clone()));
            for status in [root, other] {
                SAID.with(|s| s.borrow_mut().clear());
                let code = check_settings_on(status, &l, &given, None);
                let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
                assert_eq!(code, Some(ExitCode::from(EX_CONFIG)), "{said:#?}");
                assert!(
                    said.iter()
                        .any(|s| s.contains("TOML parse error at line 3")),
                    "{before:?}: {said:#?}"
                );
                shown.extend(said.into_iter().filter(|s| sample.shows_in(s)));
            }
            HOST.with(|h| *h.borrow_mut() = None);
        }
        assert!(shown.is_empty(), "the token shows in {shown:#?}");
    }
}
