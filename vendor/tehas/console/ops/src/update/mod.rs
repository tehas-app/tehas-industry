//! What `tehas update` decides and does. libexec/update execs `run`, which does
//! the whole of it; the other verbs are the console's half of the hand-over,
//! `api` and `finish`, and the questions install.sh asks.
//!
//!   console update run <console> <arguments>
//!   console update api
//!   console update adapter wait <home> <seconds>
//!   console update assets <host dir> <stage dir>
//!   console update carry
//!   console update finish --plan <file> --install-out <file> \
//!     --install-err <file> --install-rc <n>
//!   console update release source|installed|newest|keep
//!   console update release older|stale <version> <version>
//!   console update files [--check] [--no-steps <source>]... [--sync <name>]... [--kit <path>] <root> <host>
//!   console update files write <path>
//!   console update findings <euid> [<bash>]
//!   console update keeps <home> <work dir>
//!   console update leftovers [--check] <home>
//!   console update cycles <home>
//!   console update units
//!   console update login <root> <login command> <marker>
//!   console update root-step <root>
//!   console update root-unit <root> <unit file> <id> <instance>
//!   console update pi <instance> <generic settings> <provider> <model> <out>
//!   console update programs <home> release|build|lab <tree> <program>...
//!   console update programs stamp <installed program> release|<source sum>
//!   console update retired
//!   console update report <root> <instance> <options>
//!   console update notes <root> <options>
//!   console update sandbox <host versions> <checkout versions> <dockerfile> <recorded> <installed kit.json> <offered kit.json>
//!   console update sources <workspace> <package>...
//!   console update steps ids|units|valid <line>|owed|for <source>...|record <source>...
//!   console update tree <root>
//!   console update wait update|dispatch
//!
//! `run` is in src/update/run.rs and holds the lock, src/update/lock.rs. Its
//! steps are here: `parse` judges the arguments before any setting is read, and
//! answers --help. `gate` says, with the settings loaded and before the lock,
//! whether this run may go on. `prepare` runs under the lock: it reads the steps
//! an earlier run owes, then moves the code, the checkout in src/update/checkout.rs or a release
//! in src/update/release.rs, whose 2.0 to 2.1 path stands rehearsed host free
//! in src/update/rehearsal.rs. It leaves what comes next in the plan file. `api`
//! says which of these this console speaks: install.sh may have replaced it while
//! the update ran, and the one left has to finish it. `finish` reads install.sh's
//! answer and runs the follow-ups, see src/update/finish.rs. `release` answers
//! one question about the releases, and `steps` names the steps and records them
//! for install.sh, see src/update/steps.rs. `programs` says which compiled
//! programs install.sh installs and writes their stamps, see
//! src/update/programs.rs. `findings` is what install.sh finds
//! wrong with the instance before it changes anything, see
//! src/update/findings.rs. `keeps`, `units` and `login` are three questions
//! about the host, see src/update/host.rs. `root-step` words what a person does
//! as root and `root-unit` says whether the adapter host's unit owes it, see
//! src/update/root.rs. `pi` makes Pi's settings and model list from the
//! instance, see src/update/pi.rs. `retired` names the files an older tehas
//! installed, `report` is the --check report and `notes` what a real run says
//! about the slice and the sandbox image, see src/update/report.rs. `sandbox`
//! says whether install.sh owes the sandbox build, see src/update/sandbox.rs.
//! `leftovers` and `cycles` take back files an earlier run left in the home,
//! see src/update/leftovers.rs. `tree` names the commit and the version of the
//! tree install.sh installs from, see src/update/tree.rs.
//! `assets` stages the dashboard's files for install.sh, with each tag-named
//! script and stylesheet under a content-hashed name, see src/update/assets.rs.
//! `sources`
//! gives install.sh the
//! checksum of each program's source, see src/update/sources.rs. `wait` says how long a lock is waited
//! for, see src/update/wait.rs. Whether a run may go to its version at all is
//! src/update/way.rs, and whether the industry before the host serves it is
//! src/update/ahead.rs. `adapter` waits for the adapter host's socket
//! after install.sh restarted its unit, see src/update/adapter.rs. `files` makes install.sh's copies, see
//! src/update/files.rs. `carry` is install.sh's one call of the pause carry,
//! under the dispatcher's hold before the first copy of a program, see
//! src/update/carry.rs; `finish` holds back a `--pending` run whose carry
//! has not had its one. Whether the app's cycle token can push, which a real
//! run and the --check report both prove, is src/update/push.rs.
//!
//! Every program is spawned by name from PATH, so a host's own tool, or a
//! test's stub, answers. Each call outside goes through `timeout`, and only
//! what the message says it waited for is waited for.
//!
//! Exit: as each verb says; 64 usage, 69 a pause which could not be
//! carried, 78 a setting is missing.

mod adapter;
mod ahead;
mod assets;
mod back;
pub mod carry;
mod checkout;
pub mod entry;
mod files;
pub(crate) mod findings;
pub(crate) mod finish;
pub(crate) mod host;
mod judge;
#[cfg(test)]
mod kit;
mod leftovers;
pub(crate) mod lock;
#[cfg(test)]
mod pages;
mod pi;
mod programs;
pub(crate) mod push;
#[cfg(test)]
mod rehearsal;
pub mod release;
mod report;
pub(crate) mod root;
mod run;
mod sandbox;
mod sources;
pub(crate) mod steps;
mod tree;
#[cfg(test)]
mod types;
mod wait;
mod way;

use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};
use tehas_core::call;
use tehas_core::home::{Home, State};

/// What `console update api` answers. `run` passes this plan and these
/// arguments to `finish`; a console that answers anything
/// else cannot finish it.
const API: u8 = 1;

/// `gate`: go on, with no lock to take: --check changes nothing on the host.
const NO_LOCK: u8 = 98;

const USAGE: &str = include_str!("../../../src/usage/update.txt");

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Mode {
    #[default]
    Update,
    Check,
    Pending,
}

impl Mode {
    fn parse(word: &str) -> Option<Mode> {
        match word {
            "update" => Some(Mode::Update),
            "check" => Some(Mode::Check),
            "pending" => Some(Mode::Pending),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Mode::Update => "update",
            Mode::Check => "check",
            Mode::Pending => "pending",
        }
    }
}

/// What a run of `tehas update` knows at one step and the next needs. It is a
/// file because the steps are separate programs, and the console that finishes
/// a run may be another one than the console that began it: `API` is what says
/// the two read this file alike.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Plan {
    pub mode: Mode,
    /// git or release; nothing for --pending, which asks neither.
    pub from: String,
    /// The tree install.sh runs from.
    pub tree: String,
    /// --check found something to update.
    pub found: bool,
    /// A version that ran here before has its image again.
    pub reused: bool,
    /// The steps an earlier run owes, read before install.sh ran.
    pub leftover: Vec<String>,
    /// The lines of that record no step here knows.
    pub unknown: Vec<String>,
    /// The run is over and went well: nothing is left for install.sh or
    /// `finish`. Not written to the plan file.
    pub over: bool,
    /// What a release switch moved before install.sh ran. Not written to the
    /// plan file: the console that began the run puts it back.
    pub undo: Option<Undo>,
}

/// What a release switch moved, so an install.sh that does not finish leaves
/// the host on the version it ran.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Undo {
    /// The version current was pointed at.
    pub to: String,
    /// The version current named before, empty for the platform checkout.
    pub was: String,
    /// The image the uid tag named before a reused image took it.
    pub image: Option<String>,
}

/// What `prepare` leaves for `run`.
#[derive(Debug, PartialEq)]
pub(crate) enum Prepared {
    /// The plan file is written: run install.sh, then `finish`. What to put
    /// back when install.sh fails.
    Planned(Option<Undo>),
    /// The run is over and went well.
    Over,
}

impl Plan {
    fn text(&self) -> String {
        // An older libexec/update reads the first two lines.
        let mut text = format!(
            "tree={}\nmode={}\nfrom={}\nfound={}\nreused={}\n",
            self.tree,
            self.mode.word(),
            self.from,
            self.found as u8,
            self.reused as u8
        );
        for line in &self.leftover {
            text.push_str(&format!("leftover={line}\n"));
        }
        for line in &self.unknown {
            text.push_str(&format!("unknown={line}\n"));
        }
        text
    }

    fn parse(text: &str) -> Option<Plan> {
        let mut plan = Plan::default();
        for line in text.lines() {
            let (key, value) = line.split_once('=')?;
            match key {
                "mode" => plan.mode = Mode::parse(value)?,
                "from" => plan.from = value.to_string(),
                "tree" => plan.tree = value.to_string(),
                "found" => plan.found = value != "0",
                "reused" => plan.reused = value != "0",
                "leftover" => plan.leftover.push(value.to_string()),
                "unknown" => plan.unknown.push(value.to_string()),
                _ => return None,
            }
        }
        Some(plan)
    }

    fn read(file: &Path) -> Option<Plan> {
        Plan::parse(&fs::read_to_string(file).ok()?)
    }

    fn write(&self, file: &Path) -> io::Result<()> {
        fs::write(file, self.text())
    }
}

/// The words a program prints, line by line. A closed standard output does not
/// stop an update halfway, so nothing here panics on one.
pub(crate) fn say(line: &str) {
    let _ = writeln!(io::stdout(), "{line}");
}

pub(crate) fn tell(line: &str) {
    let _ = writeln!(io::stderr(), "{line}");
}

/// What `tehas_err` of lib/config.sh prints.
pub(crate) fn fault(line: &str) {
    tell(&format!("tehas: {line}"));
}

pub(crate) fn code(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

/// How long a call that outlived its limit is given to stop after the TERM.
const KILL_AFTER: &str = "60";

/// A program under `timeout -k 60 <seconds>`. Without the kill, timeout waits
/// for as long as a child that ignores the TERM takes, and so does whoever
/// reads the child's output to its end.
pub(crate) fn timed(seconds: u32, program: impl AsRef<std::ffi::OsStr>) -> Command {
    crate::store::bounded(KILL_AFTER, &seconds.to_string(), program)
}

/// What a command printed on standard output, as a `$(...)` of the shell gives
/// it, with its exit status: 127 for one that could not be started. Its own end
/// ends the wait, whatever it left running.
pub(crate) fn output(cmd: &mut Command) -> (i32, String) {
    let (rc, said, _) = output_and_end(cmd);
    (rc, said)
}

/// [`output`], and whether the output ended with the command. Where it did not, an
/// empty answer is no proof that there was nothing to say.
pub(crate) fn output_and_end(cmd: &mut Command) -> (i32, String, bool) {
    match call::out_until_its_end(cmd) {
        Ok((rc, said, whole)) => (
            rc,
            String::from_utf8_lossy(&said)
                .trim_end_matches('\n')
                .to_string(),
            whole,
        ),
        Err(_) => (127, String::new(), false),
    }
}

/// Whether a command ended well with nothing of it on the terminal.
pub(crate) fn quiet(cmd: &mut Command) -> bool {
    cmd.stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The first line of a file, or nothing, as `head -n 1` gives it.
pub(crate) fn first_line(file: &Path) -> String {
    let mut text = Vec::new();
    if fs::File::open(file)
        .and_then(|mut f| f.read_to_end(&mut text))
        .is_err()
    {
        return String::new();
    }
    let line = text.split(|b| *b == b'\n').next().unwrap_or_default();
    String::from_utf8_lossy(line).into_owned()
}

/// A new directory of this account's alone, `<parent>/<prefix>XXXXXX`.
pub(crate) fn temp_dir(parent: &Path, prefix: &str) -> io::Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let seed = u64::from(std::process::id()) << 32 | u64::from(nanos);
    let next = |n| {
        let n = u64::from(n);
        Ok(format!(
            "{prefix}{:06x}",
            seed.wrapping_add(n).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40
        ))
    };
    tehas_core::file::fresh(parent, 64, next, |dir| {
        fs::DirBuilder::new().mode(0o700).create(dir)
    })
}

/// The settings an update reads. `TEHAS_HOME` is what the script's `tehas_load`
/// left; without it nothing here knows where it is.
pub(crate) struct Host {
    pub home: PathBuf,
    pub image: String,
    /// TEHAS_UPDATE_FROM: `git` or `release`, else told from the home.
    pub from: String,
}

impl Host {
    pub fn from_env() -> Option<Host> {
        let home = env::var_os("TEHAS_HOME").filter(|h| !h.is_empty())?;
        Some(Host {
            home: PathBuf::from(home),
            image: env::var("PI_ENSEMBLE_IMAGE").unwrap_or_default(),
            from: env::var("TEHAS_UPDATE_FROM").unwrap_or_default(),
        })
    }

    pub fn checkout(&self) -> PathBuf {
        self.home.join("platform")
    }

    pub fn current(&self) -> PathBuf {
        self.home.join("current")
    }
}

pub(crate) fn host_or_refuse() -> Result<Host, u8> {
    Host::from_env().ok_or_else(|| {
        tell("console update: TEHAS_HOME is not set");
        78
    })
}

/// What a person asked for. The words have been judged before this is made.
#[derive(Debug, Default, PartialEq)]
struct Asked {
    mode: Mode,
    to: Option<String>,
    /// The logins whose new user id a person confirmed (src/ids.rs).
    accept: Vec<String>,
}

/// The arguments of `tehas update`, none when --help answered them, or the
/// status they end the run with. The
/// pair of --pending and another mode is refused whichever way round it was
/// written and before the settings are read: a program that asks for two modes
/// gets 64, not the answer of the one that happened to be read last.
fn parse(given: &[String]) -> Result<Option<Asked>, u8> {
    let joined = given.join(" ");
    let help = format!(" {joined} ");
    if help.contains(" -h ") || help.contains(" --help ") {
        if given.len() != 1 {
            tell(&format!(
                "tehas update: --help takes no other argument, got {joined}"
            ));
            let _ = io::stderr().write_all(USAGE.as_bytes());
            return Err(64);
        }
        let _ = io::stdout().write_all(USAGE.as_bytes());
        return Ok(None);
    }
    let (mut checked, mut pending) = (false, false);
    let mut to = String::new();
    let mut accept = Vec::new();
    let mut words = given.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--check" => checked = true,
            "--pending" => pending = true,
            "--to" => match words.next() {
                Some(version) => to = version.clone(),
                None => {
                    tell("tehas update: --to needs a version");
                    return Err(64);
                }
            },
            "--accept-id" => match words.next() {
                Some(login) => accept.push(login.clone()),
                None => {
                    tell("tehas update: --accept-id needs a login");
                    return Err(64);
                }
            },
            _ => {
                tell(&format!("tehas update: unknown argument: {word}"));
                let _ = io::stderr().write_all(USAGE.as_bytes());
                return Err(64);
            }
        }
    }
    if pending && (checked || !to.is_empty()) {
        let other = match (checked, to.is_empty()) {
            (true, false) => "--check --to",
            (true, true) => "--check",
            _ => "--to",
        };
        tell(&format!(
            "tehas update: --pending runs the recorded follow-ups, and does not go with {other}"
        ));
        tell("  it takes neither --check nor --to");
        return Err(64);
    }
    if !accept.is_empty() && (pending || checked) {
        tell("tehas update: --accept-id records an id, and does not go with --check or --pending");
        return Err(64);
    }
    if !to.is_empty() && !release::tag_ok(&to) {
        tell(&format!(
            "tehas update: --to takes a version vX.Y.Z, got: {to}"
        ));
        return Err(64);
    }
    let mode = if pending {
        Mode::Pending
    } else if checked {
        Mode::Check
    } else {
        Mode::Update
    };
    Ok(Some(Asked {
        mode,
        to: (!to.is_empty()).then_some(to),
        accept,
    }))
}

/// Reading `state/update-hold`. The file's text is never read: its being
/// there is the hold. Only a name the file system does not know is no hold;
/// a name it knows but cannot read through, such as a dangling link or one
/// below a plain file, is taken as a hold, as every hold of `state/` is.
enum Hold {
    Missing,
    Held,
    Unreadable,
}

fn read_hold(file: &Path) -> Hold {
    match fs::symlink_metadata(file) {
        Ok(_) => Hold::Held,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Hold::Missing,
        Err(_) => Hold::Unreadable,
    }
}

/// What is decided with the settings loaded, before the lock. --to names its
/// version, so it is not held: the hold keeps a plain update from moving the host
/// on after a person moved it. --pending moves nothing either, so a host rolled
/// back by hand still finishes the follow-ups install.sh recorded for it.
/// Only a hold file that is not there is no hold: one that cannot be read
/// holds as well as one that can, so damage cannot let an update through.
fn pass(host: &Host, asked: &Asked) -> u8 {
    if asked.mode == Mode::Pending {
        return 0;
    }
    let from = match release::source(host) {
        Ok(from) => from,
        Err(rc) => return rc,
    };
    if asked.to.is_some() && from != "release" {
        tell("tehas update: --to installs a release, and this host updates from its platform checkout (TEHAS_UPDATE_FROM=git); nothing was changed");
        return 64;
    }
    // Here and not beside the target's other checks: the ids are recorded
    // before those.
    let named = asked.to.as_deref();
    if let Some(words) = named
        .filter(|_| crate::github::names_upstream())
        .and_then(|to| way::back(to, way::running(host)))
    {
        tell(&words);
        return tehas_core::exit::SETTINGS;
    }
    let hold = Home::new(&host.home).state(State::UpdateHold);
    if asked.to.is_none() {
        match read_hold(&hold) {
            Hold::Missing => {}
            Hold::Held => {
                if asked.mode == Mode::Update {
                    tell(&format!(
                        "tehas update: {} exists, the platform is held where it is; nothing was changed. Remove the file to update.",
                        hold.display()
                    ));
                    return 1;
                }
                tell(&format!(
                    "tehas update: {} exists; an update will not move the checkout until it is removed",
                    hold.display()
                ));
            }
            Hold::Unreadable => {
                if asked.mode == Mode::Update {
                    tell(&format!(
                        "tehas update: {} cannot be read, and is taken as a hold; nothing was changed. Remove the file to update.",
                        hold.display()
                    ));
                    return 1;
                }
                tell(&format!(
                    "tehas update: {} cannot be read, and is taken as a hold; an update will not move the checkout until it is removed",
                    hold.display()
                ));
            }
        }
    }
    // .git is a directory in a clone and a file in a worktree or a submodule.
    let checkout = host.checkout();
    if from == "git" && (!checkout.join(".git").exists() || !checkout.join("install.sh").is_file())
    {
        tell(&format!(
            "tehas update: no platform checkout at {}. Clone the platform repository there, or run ./install.sh from wherever you keep it.",
            checkout.display()
        ));
        return 78;
    }
    0
}

/// With the settings loaded, before the lock: 0 take the lock and go on, 98 go
/// on with no lock, else the status of the run.
fn gate(asked: &Asked) -> u8 {
    let host = match host_or_refuse() {
        Ok(host) => host,
        Err(rc) => return rc,
    };
    match pass(&host, asked) {
        0 if asked.mode == Mode::Check => NO_LOCK,
        // The ids before anything moves: a login that changed hands stops
        // the update, and --accept-id is the person's word that it did not.
        0 if asked.mode == Mode::Update => match the_ids_and_the_pin(&asked.accept) {
            0 => crate::ids::give_the_bot_its_identity_here(),
            rc => rc,
        },
        0 if asked.mode == Mode::Pending => the_owed_ids(),
        rc => rc,
    }
}

/// --pending, before the lock: the ids a setup on the upstream road could
/// not record when no host answered then, with the pin it left owed and
/// git's identity of the bot. Ids on record are not asked about again, so
/// the run asks no mint and stays as offline as before. No adapter host
/// that answers yet ends 75 with one line, nothing written and no recorded
/// step run: the same --pending finishes them once the host answers. A
/// mint the host refused ends 78 and names it, as `tehas update` does.
/// With no bot login set the bot owes neither an id nor git's identity.
fn the_owed_ids() -> u8 {
    if !crate::ids::owed_here() {
        return 0;
    }
    match ids_and_pin(&[]) {
        Ok(0) if crate::ids::names_a_bot_here() => crate::ids::give_the_bot_its_identity_here(),
        Ok(rc) => rc,
        Err(true) => {
            tell(&mint_refused("tehas update --pending"));
            tehas_core::exit::SETTINGS
        }
        Err(false) => {
            tell("tehas update: the ids of the accounts are still owed: no token was minted through the upstream, so nothing was recorded and no follow-up ran; once the adapter host answers, run tehas update --pending again");
            tehas_core::exit::ids::NO_MINT
        }
    }
}

/// The line of a mint the adapter host refused, naming the command to run
/// again once the refusal is fixed.
fn mint_refused(again: &str) -> String {
    format!("tehas update: no token was minted through the upstream: the mint was refused, so the ids of the accounts were not recorded and nothing moved: fix what the refusal above names, then run {again} again")
}

/// The ids of the accounts, and on the upstream path the project pin a
/// setup left to this run when no host answered then. A record that
/// stands is not asked about again at the upgrade and the hold is at the
/// mint: the direct path records the id in the run itself, before its
/// follow-ups start anything, never at the gate where the lock and the
/// record own their exits (tehas-app/tehas-factory#5226). A mint that
/// cannot be had is 78 with its own line naming the mint, never the 75
/// the command may pass on: the deferral was the setup's word for a host
/// that was not up yet, and an update that cannot reach the host has
/// nothing to move on.
pub(crate) fn the_ids_and_the_pin(accept: &[String]) -> u8 {
    match ids_and_pin(accept) {
        Ok(rc) => return rc,
        Err(false) => tell("tehas update: no token was minted through the upstream: no adapter host answers, so the ids of the accounts were not recorded and nothing moved: bring the adapter host up, or drop the upstream setting"),
        Err(true) => tell(&mint_refused("tehas update")),
    }
    tehas_core::exit::SETTINGS
}

/// The ids of the accounts, and on the upstream path the pin before them:
/// the status of the record, or no token minted through the upstream,
/// with whether an adapter host was reached to refuse it.
fn ids_and_pin(accept: &[String]) -> Result<u8, bool> {
    if !crate::github::names_upstream() {
        // The direct path asks nothing of the pin before the lock: the
        // new program puts the id on record before its follow-ups run,
        // and every mint of it is held to the record.
        return Ok(crate::ids::record_here(accept));
    }
    let ended = crate::ids::record_then(
        accept,
        &mut || match crate::setup::record_the_upstream_pin() {
            Ok(()) => 0,
            Err(line) => {
                tell(&format!("tehas update: {line}: nothing moved"));
                tehas_core::exit::SETTINGS
            }
        },
    );
    match ended {
        crate::ids::Ended::NoMint { reached } => Err(reached),
        ended => Ok(ended.code()),
    }
}

/// The steps an earlier run was asked for and did not finish are still owed:
/// install.sh's report of what changed is spent by the run that made the copies.
/// A line no step here knows is not owed work this command can do; it is named
/// at the end, kept in the record, and the run ends red.
fn leftover(host: &Host, plan: &mut Plan) -> u8 {
    let Ok(record) = steps::read_record(&host.home) else {
        tell("update: the follow-up record is there but cannot be read; nothing was run");
        return 1;
    };
    let (known, unknown): (Vec<String>, Vec<String>) =
        record.into_iter().partition(|line| steps::valid(line));
    if !known.is_empty() {
        tell(&format!(
            "update: {} follow-up(s) an earlier run did not finish (see {})",
            known.len(),
            steps::record_file(&host.home).display()
        ));
        for line in &known {
            tell(&format!("  next: {line}"));
        }
    }
    let nothing = known.is_empty() && unknown.is_empty();
    plan.leftover = known;
    plan.unknown = unknown;
    if plan.mode == Mode::Pending && nothing {
        say("update: nothing is owed");
        plan.over = true;
    }
    0
}

/// Under the lock: what the run does next, with the plan written to `file`, or
/// the status it ends with.
fn prepare(file: &Path, asked: &Asked, site: release::Releases) -> Result<Prepared, u8> {
    let host = host_or_refuse()?;
    let mut plan = Plan {
        mode: asked.mode,
        ..Plan::default()
    };
    let ok = |rc: u8| if rc == 0 { Ok(()) } else { Err(rc) };
    ok(leftover(&host, &mut plan))?;
    // The fetch rule (tehas-app/tehas-factory#4792): the entry packages of
    // the release's own default entries are fetched over https with no
    // credential, and each hash is checked against the entry's own, here,
    // under the lock, before the code moves and before install.sh runs:
    // nothing of the host has stopped or started at this point, so a
    // package that is not the one its entry names refuses the run while
    // the host still runs as it did. --check changes nothing and
    // --pending runs only recorded steps, so neither asks the entries
    // anything.
    if plan.mode == Mode::Update {
        entry::check(&host, site)?;
    }
    // --pending reads no checkout and no remote: the record is the whole of the
    // work, so a host whose checkout is at a release tag finishes its install.
    if plan.mode != Mode::Pending {
        plan.from = release::source(&host)?.to_string();
        ok(if plan.from == "git" {
            checkout::pull(&host, &mut plan)
        } else {
            release::go(site, &host, asked.to.as_deref(), &mut plan)
        })?;
    }
    if plan.over {
        return Ok(Prepared::Over);
    }
    if plan.write(file).is_err() {
        tell(&format!(
            "tehas update: could not write {}; run tehas update again to finish",
            file.display()
        ));
        if let Some(undo) = &plan.undo {
            release::undo(&host, undo);
        }
        return Err(1);
    }
    Ok(Prepared::Planned(plan.undo.take()))
}

/// `site` makes the code host handle on tehas's release project.
/// `carry_tickets` makes the one-shot handle `carry` reads the old control
/// issue with; the console's wiring builds it, as ops names no adapter.
/// `fetch` and `check` carry the signed vetted list to the finish step,
/// from the same wiring: ops names no code host of its own.
pub fn main(
    given: &[String],
    site: release::Releases,
    carry_tickets: &dyn Fn() -> Option<Box<dyn tehas_ports::Tickets>>,
    fetch: &crate::ListFetch,
    check: &crate::ListCheck,
) -> u8 {
    match given.split_first() {
        Some((verb, rest)) if verb == "run" => run::main(rest, site),
        Some((verb, [])) if verb == "carry" => carry::verb(carry_tickets),
        Some((verb, [])) if verb == "api" => {
            say(&API.to_string());
            0
        }
        Some((verb, rest)) if verb == "finish" => finish::main(rest, fetch, check),
        Some((verb, rest)) if verb == "release" => release::verb(rest, site),
        Some((verb, rest)) if verb == "files" => files::verb(rest),
        Some((verb, rest)) if verb == "findings" => findings::verb(rest),
        Some((verb, rest)) if verb == "keeps" => host::keeps_verb(rest),
        Some((verb, rest)) if verb == "leftovers" => leftovers::leftovers_verb(rest),
        Some((verb, rest)) if verb == "cycles" => leftovers::cycles_verb(rest),
        Some((verb, rest)) if verb == "tree" => tree::verb(rest),
        Some((verb, rest)) if verb == "units" => host::units_verb(rest),
        Some((verb, rest)) if verb == "featured" => host::featured_verb(rest),
        Some((verb, rest)) if verb == "login" => host::login_verb(rest),
        Some((verb, rest)) if verb == "root-step" => root::verb(rest),
        Some((verb, rest)) if verb == "root-unit" => root::unit_verb(rest),
        Some((verb, rest)) if verb == "pi" => pi::verb(rest),
        Some((verb, rest)) if verb == "programs" => programs::verb(rest),
        Some((verb, rest)) if verb == "retired" => report::retired_verb(rest),
        Some((verb, rest)) if verb == "report" => report::report_verb(rest),
        Some((verb, rest)) if verb == "notes" => report::notes_verb(rest),
        Some((verb, rest)) if verb == "sandbox" => sandbox::verb(rest),
        Some((verb, rest)) if verb == "assets" => assets::verb(rest),
        Some((verb, rest)) if verb == "sources" => sources::verb(rest),
        Some((verb, rest)) if verb == "steps" => steps::verb(rest),
        Some((verb, rest)) if verb == "wait" => wait::verb(rest),
        Some((verb, rest)) if verb == "adapter" => adapter::verb(rest),
        _ => {
            tell("console update: usage: run <console> <arguments> | api | adapter wait <home> <seconds> | carry | finish | files <options> <root> <host> | files write <path> | findings <euid> [<bash>] | keeps <home> <work dir> | leftovers [--check] <home> | cycles <home> | tree <root> | units <env file> | featured | login <root> <login command> <marker> | root-step <root> | root-unit <root> <unit file> <id> <instance> | pi <instance> <generic settings> <provider> <model> <out> | programs <home> release|build <tree> <program>... | programs stamp <program> release|<source sum> | release <question> | retired | report <root> <instance> <options> | notes <root> <options> | sandbox <host versions> <checkout versions> <dockerfile> <recorded> | assets <host dir> <stage dir> | sources <workspace> <package>... | steps <question> | wait update|dispatch");
            64
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::fs;
    use std::path::{Path, PathBuf};

    use tehas_core::testdir::TestDir;

    /// A directory of a test's own, gone when the test ends.
    pub struct Dir(pub TestDir);

    pub fn dir(name: &str) -> Dir {
        Dir(TestDir::new(&format!("update-{name}")))
    }

    impl Dir {
        pub fn file(&self, name: impl AsRef<Path>, text: &str) -> PathBuf {
            let path: PathBuf = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap_or(Path::new("/"))).unwrap();
            fs::write(&path, text).unwrap();
            path
        }
    }

    /// The gate of `tehas update --pending`, over this process's settings.
    pub fn pending_gate() -> u8 {
        super::gate(&super::Asked {
            mode: super::Mode::Pending,
            ..Default::default()
        })
    }

    /// The entry list of the release told its kit ground by the law that
    /// asks: with `kit` given, the adapter's entry names that kit file
    /// and those names; given nothing, the entry names no kit. The laws
    /// of the kit stand on an entry of their own through this one
    /// helper, and none of them reads the kit of the shipped entry,
    /// which names a kit of its own since the fourteenth plugin alpha
    /// (tehas-app/tehas-factory#5586).
    pub fn kit_told(text: &str, kit: Option<(&str, &[&str])>) -> String {
        let mut held: serde_json::Value = serde_json::from_str(text).unwrap();
        for e in held["entries"].as_array_mut().unwrap() {
            if e["entry"]["container_hosts"].is_array() {
                match kit {
                    Some((hash, names)) => {
                        e["entry"]["kit_sha256"] = serde_json::json!(hash);
                        e["entry"]["kit_names"] = serde_json::json!(names);
                    }
                    None => {
                        e["entry"]["kit_sha256"] = serde_json::Value::Null;
                        e["entry"]["kit_names"] = serde_json::Value::Null;
                    }
                }
            }
        }
        held.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::dir;
    use super::*;

    #[test]
    fn the_plan_reads_back_as_it_was_written() {
        let plan = Plan {
            mode: Mode::Check,
            from: "release".into(),
            tree: "/h/cur=rent".into(),
            found: true,
            reused: false,
            leftover: vec!["docs --force-recreate".into(), "sandbox".into()],
            unknown: vec!["rm -rf something=else".into()],
            over: false,
            undo: None,
        };
        assert_eq!(Plan::parse(&plan.text()).unwrap(), plan);
        assert_eq!(
            Plan::parse(&Plan::default().text()).unwrap(),
            Plan::default()
        );
        assert!(plan.text().starts_with("tree=/h/cur=rent\nmode=check\n"));
    }

    #[test]
    fn a_plan_this_console_cannot_read_is_no_plan() {
        assert_eq!(Plan::parse("no equals sign\n"), None);
        assert_eq!(Plan::parse("mode=later\n"), None);
        assert_eq!(Plan::parse("newer=1\n"), None);
    }

    fn words(given: &[&str]) -> Vec<String> {
        given.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn the_arguments_name_a_mode_and_a_version() {
        let asked = |given: &[&str]| parse(&words(given)).map(Option::unwrap);
        assert_eq!(asked(&[]), Ok(Asked::default()));
        assert_eq!(asked(&["--check"]).unwrap().mode, Mode::Check);
        assert_eq!(asked(&["--pending"]).unwrap().mode, Mode::Pending);
        let to = asked(&["--check", "--to", "v1.2.3"]).unwrap();
        assert_eq!((to.mode, to.to.as_deref()), (Mode::Check, Some("v1.2.3")));
        // An empty version is no version asked for.
        assert_eq!(asked(&["--to", ""]), Ok(Asked::default()));
        let accept = asked(&["--accept-id", "alice", "--accept-id", "bob"]).unwrap();
        assert_eq!(
            (accept.mode, accept.accept),
            (Mode::Update, words(&["alice", "bob"]))
        );
    }

    #[test]
    fn a_wrong_argument_is_64_and_help_is_the_whole_answer() {
        for bad in [
            &["--dryrun"][..],
            &["--to"],
            &["--to", "latest"],
            &["--to", "1.2.3"],
            &["--check", "--help"],
            &["-h", "--check"],
            &["--to", "--help"],
            &["--pending", "--check"],
            &["--check", "--pending"],
            &["--pending", "--to", "v1.2.3"],
            &["--to", "v1.2.3", "--pending"],
            &["--accept-id"],
            &["--accept-id", "alice", "--check"],
            &["--pending", "--accept-id", "alice"],
        ] {
            assert_eq!(parse(&words(bad)), Err(64), "{bad:?}");
        }
        assert_eq!(parse(&words(&["--help"])), Ok(None));
        assert_eq!(parse(&words(&["-h"])), Ok(None));
        assert!(matches!(parse(&words(&["--pending"])), Ok(Some(_))));
    }

    #[test]
    fn the_usage_names_every_form() {
        for form in [
            "--check",
            "--pending",
            "--to vX.Y.Z",
            "--accept-id <login>",
            "-h|--help",
        ] {
            assert!(USAGE.contains(form), "{form}");
        }
    }

    fn home(d: &testing::Dir) -> Host {
        Host {
            home: d.0.to_path_buf(),
            image: String::new(),
            from: String::new(),
        }
    }

    fn asked(mode: Mode, to: Option<&str>) -> Asked {
        Asked {
            mode,
            to: to.map(str::to_string),
            accept: Vec::new(),
        }
    }

    /// A host that runs from a release, so `pass` asks nothing of a checkout.
    /// `state/` is there to hold a hold file, or to be made into one.
    fn release_host(d: &testing::Dir) -> Host {
        use std::os::unix::fs::symlink;
        d.file("versions/v1.0.0/VERSION", "v1.0.0\n");
        symlink("versions/v1.0.0", d.0.join("current")).unwrap();
        fs::create_dir(Home::new(d.0.path()).state_dir()).unwrap();
        home(d)
    }

    #[test]
    fn a_hold_stops_a_plain_update_and_neither_to_nor_pending_nor_check() {
        use std::os::unix::fs::symlink;
        let d = dir("gate-hold");
        d.file(Home::new(d.0.path()).state(State::UpdateHold), "");
        d.file("versions/v1.0.0/VERSION", "v1.0.0\n");
        symlink("versions/v1.0.0", d.0.join("current")).unwrap();
        let h = home(&d);
        assert_eq!(pass(&h, &asked(Mode::Update, None)), 1);
        assert_eq!(pass(&h, &asked(Mode::Check, None)), 0);
        assert_eq!(pass(&h, &asked(Mode::Update, Some("v1.0.0"))), 0);
        assert_eq!(pass(&h, &asked(Mode::Pending, None)), 0);
    }

    #[test]
    fn only_a_hold_that_is_not_there_is_no_hold() {
        let d = dir("gate-hold-missing");
        let h = release_host(&d);
        let hold = Home::new(d.0.path()).state(State::UpdateHold);
        // Nothing at the name: no hold.
        assert_eq!(pass(&h, &asked(Mode::Update, None)), 0);
        assert_eq!(pass(&h, &asked(Mode::Check, None)), 0);
        // A file that is there holds whatever its text: it is never read.
        fs::write(&hold, "held until the alpha runs\n").unwrap();
        assert_eq!(pass(&h, &asked(Mode::Update, None)), 1);
        assert_eq!(pass(&h, &asked(Mode::Check, None)), 0);
    }

    #[test]
    fn a_hold_the_system_cannot_read_holds_the_update() {
        use std::os::unix::fs::symlink;
        let d = dir("gate-hold-unreadable");
        let h = release_host(&d);
        let hold = Home::new(d.0.path()).state(State::UpdateHold);
        // A dangling link is a name the system knows and cannot read
        // through: it holds, where exists() let a plain update through.
        symlink("no-such-target", &hold).unwrap();
        assert_eq!(pass(&h, &asked(Mode::Update, None)), 1);
        assert_eq!(pass(&h, &asked(Mode::Check, None)), 0);
        // --to names its version, so it is not held whatever the file is.
        assert_eq!(pass(&h, &asked(Mode::Update, Some("v1.0.0"))), 0);
        fs::remove_file(&hold).unwrap();
        // A directory at the name is a name the system knows: it holds.
        fs::create_dir(&hold).unwrap();
        assert_eq!(pass(&h, &asked(Mode::Update, None)), 1);
        fs::remove_dir(&hold).unwrap();
        // A name below a plain file is one the system cannot read through:
        // it holds too. Here state is a file, not a directory.
        fs::remove_dir(hold.parent().unwrap()).unwrap();
        fs::write(hold.parent().unwrap(), "state").unwrap();
        assert_eq!(pass(&h, &asked(Mode::Update, None)), 1);
        assert_eq!(pass(&h, &asked(Mode::Check, None)), 0);
        assert_eq!(pass(&h, &asked(Mode::Update, Some("v1.0.0"))), 0);
    }

    #[test]
    fn a_host_with_no_checkout_and_no_current_is_not_guessed_at() {
        let d = dir("gate-bare");
        let h = home(&d);
        let run = |mode| {
            pass(
                &h,
                &Asked {
                    mode,
                    to: None,
                    accept: Vec::new(),
                },
            )
        };
        assert_eq!(run(Mode::Update), 78);
        assert_eq!(run(Mode::Check), 78);
        // --pending asks of the host only that its settings read.
        assert_eq!(run(Mode::Pending), 0);
    }

    #[test]
    fn nothing_owed_ends_pending_and_only_pending() {
        let d = dir("leftover-empty");
        let h = home(&d);
        let run = |mode| {
            let mut plan = Plan {
                mode,
                ..Plan::default()
            };
            (leftover(&h, &mut plan), plan.over)
        };
        assert_eq!(run(Mode::Pending), (0, true));
        assert_eq!(run(Mode::Update), (0, false));
        assert_eq!(run(Mode::Check), (0, false));
    }

    #[test]
    fn the_record_is_read_into_what_is_owed_and_what_no_step_knows() {
        let d = dir("leftover-lines");
        d.file(
            Home::new(d.0.path()).state(State::UpdatePending),
            "sandbox\nrenew-dashboard --now\n",
        );
        let h = home(&d);
        let mut plan = Plan {
            mode: Mode::Pending,
            ..Plan::default()
        };
        assert_eq!(leftover(&h, &mut plan), 0);
        assert_eq!(plan.leftover, ["sandbox"]);
        assert_eq!(plan.unknown, ["renew-dashboard --now"]);
    }

    #[test]
    fn a_record_that_cannot_be_read_stops_the_run() {
        let d = dir("leftover-unreadable");
        fs::create_dir_all(Home::new(d.0.path()).state(State::UpdatePending)).unwrap();
        let h = home(&d);
        assert_eq!(leftover(&h, &mut Plan::default()), 1);
    }

    #[test]
    fn the_first_line_is_what_head_gives() {
        let d = dir("first-line");
        assert_eq!(first_line(&d.file("a", "v1.2.3\nmore\n")), "v1.2.3");
        assert_eq!(first_line(&d.file("b", "v1.2.3")), "v1.2.3");
        assert_eq!(first_line(&d.0.join("none")), "");
    }

    #[test]
    fn a_temp_dir_is_private_and_new() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("temp");
        let one = temp_dir(&d.0, "release.").unwrap();
        let two = temp_dir(&d.0, "release.").unwrap();
        assert_ne!(one, two);
        assert_eq!(
            fs::metadata(&one).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert!(temp_dir(&d.0.join("none"), "x").is_err());
    }
}
