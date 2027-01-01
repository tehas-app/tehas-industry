//! What is left of `tehas update` once install.sh has run: its answer read, the
//! follow-ups it asked for run in order, the plugins fetched and built
//! (crate::plugin::update), the pi-rukas commit followed, and the tag of the
//! image a release ran with.
//!
//! Whether a service runs is a question put to Docker or to systemd, and only
//! their answer means anything, never their exit status on its own. Only silence
//! next to exit 0 says systemd reloaded its unit files. When a question cannot
//! be asked this stops with exit 1 rather than report the service as absent.
//! Each step comes off the record only after it has run.

use super::leftovers;
use super::push;
use super::release;
use super::root;
use super::steps::{self, read_record, record_file, sorted, write_record};
use super::{host_or_refuse, output, say, tell, timed, Host, Mode, Plan};
use crate::poll_timer;
use crate::store::merged;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use tehas_core::call;
use tehas_core::exit;
use tehas_core::git_call::{self, At};
use tehas_core::kept;
use tehas_core::rukas::{stays_on, LINES};

/// What `run` gives install.sh. It runs it; this says so.
pub(super) const INSTALL_LIMIT: u32 = 1800;
/// docker ps and docker compose up.
const COMPOSE_LIMIT: u32 = 180;
/// systemctl daemon-reload, is-active and restart.
const SYSTEMD_LIMIT: u32 = 60;
/// The sandbox image build. From nothing it took 46 minutes on a slow disk.
const BUILD_LIMIT: u32 = 7200;
/// tehas labels: one label made per label of this version.
const LABELS_LIMIT: u32 = 120;

/// The state words of `systemctl is-active` that mean this unit runs.
const ACTIVE: &[&str] = &[
    "active",
    "activating",
    "reloading",
    "refreshing",
    "maintenance",
    "deactivating",
];
/// The ones that leave it alone. `unknown` means systemd has no such unit here,
/// which is an answer too.
const NOT_ACTIVE: &[&str] = &["inactive", "failed", "unknown"];

fn trimmed(said: &str) -> &str {
    said.trim_end_matches('\n')
}

/// What a command said, to standard output, as `printf '%s\n'` of a `$(...)`.
fn echo(said: &str) {
    if !said.is_empty() {
        say(said);
    }
}

/// The same indented, to standard error.
fn echo_indented(said: &str) {
    if !said.is_empty() {
        for line in said.split('\n') {
            tell(&format!("  {line}"));
        }
    }
}

fn executable(file: &Path) -> bool {
    fs::metadata(file).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

/// What a line of install.sh --check says: `<label>:` and spaces, then a word.
fn says(line: &str, label: &str, words: &[&str]) -> bool {
    let Some(rest) = line.strip_prefix(label) else {
        return false;
    };
    let value = rest.trim_start_matches(' ');
    value.len() < rest.len() && words.iter().any(|w| value.starts_with(w))
}

/// install.sh --check answers 1 when it found something. Files that differ,
/// steps owed and a sandbox image behind its pi-rukas are what an update fixes; the host's tools, the slice, root's copy
/// of the command and the tests are not.
fn found_to_update(out: &str) -> bool {
    out.lines().any(|l| {
        says(l, "Installed:", &["DRIFT"])
            || says(l, "Follow-ups:", &["NOT DONE"])
            || says(l, "Sandbox:", &["BEHIND"])
    })
}

fn found_not_to_fix(out: &str) -> bool {
    out.lines().any(|l| {
        says(l, "Dependencies:", &["NOT OK"])
            || says(l, "Slice:", &["MISSING", "DIFFERS"])
            || says(l, "Login:", &["NOT CURRENT"])
            || says(l, "Tests:", &["FAILED"])
            || says(l, "Cycle token:", &["CANNOT PUSH"])
    })
}

/// The step lines install.sh printed.
fn next_lines(out: &str) -> impl Iterator<Item = &str> {
    out.split('\n').filter_map(|l| l.strip_prefix("next: "))
}

/// Everything install.sh printed but a follow-up line: this command runs the
/// ones it knows and names the ones it does not.
fn report(out: &[u8]) -> Vec<u8> {
    let mut end = out.len();
    while end > 0 && out[end - 1] == b'\n' {
        end -= 1;
    }
    if end == 0 {
        return Vec::new();
    }
    let mut shown = Vec::new();
    for line in out[..end].split(|b| *b == b'\n') {
        if !line.starts_with(b"next:") {
            shown.extend_from_slice(line);
            shown.push(b'\n');
        }
    }
    shown
}

/// What is shown of install.sh's text, and root's step out of it: the line of
/// [`PLUGINS_RUN`] with the commands under it, which the run says once the
/// follow-ups are done, so that they do not scroll it away.
fn root_step_apart(shown: &[u8]) -> (Vec<u8>, Option<String>) {
    let (mut rest, mut step) = (Vec::new(), String::new());
    let mut within = false;
    for line in shown.split_inclusive(|b| *b == b'\n') {
        let text = String::from_utf8_lossy(line);
        within = (within && text.starts_with("  "))
            || (text.starts_with("later: ") && text.contains(PLUGINS_RUN));
        if within {
            step.push_str(&text);
        } else {
            rest.extend_from_slice(line);
        }
    }
    (
        rest,
        Some(trimmed(&step).to_string()).filter(|s| !s.is_empty()),
    )
}

/// Whether install.sh already printed the follow-up about the clone.
fn asked_for_bootstrap(out: &str) -> bool {
    out.find("later: ")
        .is_some_and(|at| out[at..].contains("bootstrap.sh user"))
}

/// The four caller units bootstrap.sh writes drop ins for, so they reach the
/// adapter host through its socket directory (the `plugin_callers` of
/// bootstrap.sh). Their drop ins and the person's own socket file, five
/// files under the account's home, are what a plugins run writes for it.
const PLUGIN_CALLERS: [&str; 4] = [
    "tehas-dispatch.service",
    "tehas-cycle@.service",
    "tehas-mcp.service",
    "tehas-plugin-gate.service",
];

/// The name the socket file is said by when it is the one missing.
const SOCKET_FILE: &str = kept::ADAPTER_SOCK.name();

/// What the later line of install.sh and the one here say alike: where
/// install.sh said it, this run does not say the same step again.
const PLUGINS_RUN: &str =
    "the callers' drop ins and the person's socket file are what a plugins run writes for this account";

/// The plugins run this account still owes, as a `later:` line: the four
/// drop ins of the callers and the person's own socket file, under their
/// home. A factory that has stood alone since 2.1 reaches GitHub only once
/// a root run writes those files, and nobody reads the changelog at night,
/// so while any of the five is missing the update says the command, naming
/// what is missing. A run of plugins that died halfway leaves the callers
/// after it without their way, so one missing file is spoken for too; a
/// folder that cannot be read answers the same way as a file that is not
/// there. Only this account's own files answer for it: units of another
/// account on the host say nothing about this one, so no unit is read here.
/// The step is root's, so the update says its commands, in order and as
/// src/update/root.rs words them for the tree it installed from, and runs
/// nothing, as the other `later:` lines say commands they cannot run.
fn plugins_later(home: &Path, step: &str) -> Option<String> {
    missing_files(home).map(|missing| {
        format!(
            "later: {PLUGINS_RUN}, and {missing}; until that run goes, no call of the factory reaches the adapter and the factory starts nothing. Root's step:\n{step}"
        )
    })
}

/// Which of the five files are missing under `home`, in the words both later
/// lines say it, this one and install.sh's (src/update/adapter.rs); None when
/// all stand.
pub(super) fn missing_files(home: &Path) -> Option<String> {
    let mut missing: Vec<String> = PLUGIN_CALLERS
        .iter()
        .copied()
        .filter(|caller| {
            !home
                .join(".config/systemd/user")
                .join(format!("{caller}.d/tehas-adapter.conf"))
                .is_file()
        })
        .map(|caller| {
            caller
                .strip_suffix(".service")
                .unwrap_or(caller)
                .to_string()
        })
        .collect();
    if !kept::ADAPTER_SOCK.of_home(home).is_file() {
        missing.push(SOCKET_FILE.to_string());
    }
    (!missing.is_empty()).then(|| format!("these are missing: {}", missing.join(", ")))
}

/// The plugins line of a run whose account comes from the environment: the
/// home of the person, their login name and the instance's settings.
/// No home in the environment says nothing: the account of this run is
/// unknown. Neither does a run whose install.sh said the step already. No
/// feature switch gates the line: since 2.2 every factory needs the adapter
/// host, and the plugins switch speaks of third party plugins.
fn plugins_later_in(out: &str, tree: &Path, get: &dyn Fn(&str) -> String) -> Option<String> {
    let home = get("HOME");
    if home.is_empty() || out.contains(PLUGINS_RUN) {
        return None;
    }
    plugins_later(Path::new(&home), &root::plugins(tree, &get("USER"), get))
}

struct Run<'a> {
    host: &'a Host,
    file: String,
    /// A build this run made is already on the commit followed.
    built: bool,
}

impl Run<'_> {
    fn warn_unknown(&self, unknown: &[String]) {
        if unknown.is_empty() {
            return;
        }
        tell(&format!(
            "WARN: {} step line(s) name no step this command knows; they were not run and stay recorded in {}",
            unknown.len(),
            self.file
        ));
        for line in unknown {
            tell(&format!("  next: {line}"));
        }
    }

    /// A compose server is renewed only where it already runs: an update keeps a
    /// service the host is using current, it does not add one to the host. The
    /// question is one plain ps on the project name the compose file pins.
    fn compose_up(&self, name: &str, project: &str, file: &Path, args: &[&str]) -> bool {
        if !file.is_file() {
            tell(&format!(
                "{name}: {} is not installed, left alone",
                file.display()
            ));
            return false;
        }
        let (rc, running) = merged(timed(COMPOSE_LIMIT, "docker").args([
            "ps".to_string(),
            "--quiet".to_string(),
            "--filter".to_string(),
            format!("label=com.docker.compose.project={project}"),
        ]));
        let running = trimmed(&running);
        if rc != 0 {
            tell(&format!("{name}: docker ps failed; the step is not done"));
            if rc == 124 {
                tell(&format!("  docker gave no answer in {COMPOSE_LIMIT}s"));
            }
            echo_indented(running);
            return false;
        }
        if running.is_empty() {
            say(&format!("{name}: not running on this host, left alone"));
            return true;
        }
        say(&format!("{name}: updating the container"));
        let (rc, said) = merged(
            timed(COMPOSE_LIMIT, "docker")
                .args(["compose", "-f"])
                .arg(file)
                .args(["up", "-d"])
                .args(args),
        );
        echo(trimmed(&said));
        match rc {
            0 => true,
            124 => {
                tell(&format!(
                    "{name}: docker compose gave no answer in {COMPOSE_LIMIT}s; the step is not done"
                ));
                false
            }
            _ => {
                tell(&format!("{name}: docker compose exited {rc}"));
                false
            }
        }
    }

    /// This never enables a unit: it restarts the ones that were active and
    /// leaves the rest as the operator left them. The reload comes first, because
    /// a unit file copied onto the host is not in effect until systemd read it.
    fn restart_units(&self, units: &[&str]) -> bool {
        let (rc, said) =
            merged(timed(SYSTEMD_LIMIT, "systemctl").args(["--user", "daemon-reload"]));
        let said = trimmed(&said);
        if rc == 124 {
            tell(&format!("systemd: systemctl --user daemon-reload gave no answer in {SYSTEMD_LIMIT}s; no unit was restarted, and the step is not done"));
            return false;
        }
        if rc != 0 || !said.is_empty() {
            let reason = if rc != 0 {
                "did not run"
            } else {
                "answered with text"
            };
            tell(&format!("systemd: systemctl --user daemon-reload {reason}; the changed unit files are not in effect, no unit was restarted, and the step is not done"));
            echo_indented(said);
            return false;
        }
        let mut active = Vec::new();
        for unit in units {
            // Asked without --quiet so there is an answer to read, and only
            // systemd's own state words are read: a wrapper that prints an error
            // and exits 0 says nothing about this unit.
            let (rc, answer) =
                merged(timed(SYSTEMD_LIMIT, "systemctl").args(["--user", "is-active", unit]));
            let answer = trimmed(&answer);
            if rc == 124 {
                tell(&format!("systemd: systemctl is-active gave no answer for {unit} in {SYSTEMD_LIMIT}s; no unit was restarted"));
                return false;
            }
            if ACTIVE.contains(&answer) {
                active.push(*unit);
            } else if !NOT_ACTIVE.contains(&answer) {
                tell(&format!(
                    "systemd: systemctl is-active gave no answer for {unit}; no unit was restarted"
                ));
                echo_indented(answer);
                return false;
            }
        }
        if active.is_empty() {
            say("systemd: none of them runs on this host, left alone");
            return true;
        }
        say(&format!("systemd: restarted {}", active.join(" ")));
        let (rc, said) = merged(
            timed(SYSTEMD_LIMIT, "systemctl")
                .args(["--user", "restart"])
                .args(&active),
        );
        match rc {
            0 => true,
            124 => {
                tell(&format!(
                    "systemd: systemctl gave no answer in {SYSTEMD_LIMIT}s; the step is not done"
                ));
                false
            }
            _ => {
                tell(&format!("systemd: systemctl exited {rc}"));
                echo_indented(trimmed(&said));
                false
            }
        }
    }

    /// The sandbox image, when its Dockerfile or the versions it pins changed.
    fn build_sandbox(&mut self) -> bool {
        let build = self.host.home.join("sandbox/build.sh");
        if !executable(&build) {
            tell(&format!("sandbox: {} is not installed", build.display()));
            return false;
        }
        say("sandbox: building the image");
        self.built = true;
        let (rc, said) = merged(&mut timed(BUILD_LIMIT, &build));
        echo(trimmed(&said));
        match rc {
            0 => true,
            124 => {
                tell(&format!(
                    "sandbox: the build gave no answer in {BUILD_LIMIT}s; the step is not done"
                ));
                false
            }
            _ => {
                tell(&format!("sandbox: the build exited {rc}"));
                false
            }
        }
    }

    /// `tehas labels` by the path the host's units name, rather than by whatever
    /// `tehas` the calling account has on its PATH. With an upstream named, as
    /// the loaded settings name it, the step makes none, says why in the setup
    /// run's words, and is done.
    fn run_labels(&self) -> bool {
        let upstream = std::env::var("TEHAS_ADAPTER_UPSTREAM").unwrap_or_default();
        if tehas_core::settings::load::names_upstream(&upstream) {
            say(&format!(
                "labels: no labels made: {}",
                crate::setup::LABELS_LEFT_OUT
            ));
            return true;
        }
        let tehas = self.host.home.join("bin/tehas");
        if !executable(&tehas) {
            tell(&format!("labels: {} is not installed", tehas.display()));
            return false;
        }
        say("labels: making the tehas labels");
        let (rc, said) = merged(timed(LABELS_LIMIT, &tehas).arg("labels"));
        echo(trimmed(&said));
        match rc {
            0 => true,
            124 => {
                tell(&format!(
                    "labels: tehas labels gave no answer in {LABELS_LIMIT}s; the step is not done"
                ));
                false
            }
            _ => {
                tell(&format!(
                    "labels: tehas labels exited {rc}; the step is not done"
                ));
                false
            }
        }
    }

    /// One step: the id says which, and the arguments on the line, checked by
    /// steps::valid, say how.
    fn step(&mut self, line: &str) -> bool {
        let argv = steps::words(line);
        let Some((first, rest)) = argv.split_first() else {
            return false;
        };
        let edge = self.host.home.join("edge");
        match steps::step_id(first) {
            "units" => self.restart_units(rest),
            "sandbox" => self.build_sandbox(),
            "docs" => self.compose_up("docs", "tehas-docs", &edge.join("docs.compose.yaml"), rest),
            "edge" => self.compose_up(
                "edge",
                "tehas-edge",
                &edge.join("router.compose.yaml"),
                rest,
            ),
            "labels" => self.run_labels(),
            _ => {
                tell(&format!("WARN: no step this command knows for: {line}"));
                false
            }
        }
    }

    /// The steps still owed, then the lines no step here knows, as they came.
    fn write_pending(&self, steps: &[String], unknown: &[String]) -> bool {
        let owed: Vec<String> = steps.iter().chain(unknown).cloned().collect();
        write_record(&self.host.home, &owed).is_ok()
    }

    /// The installed versions.env names what the image follows, so an update
    /// looks upstream even when no file of tehas changed.
    fn follows_rukas(&self) -> bool {
        let versions = fs::read(self.host.home.join("versions.env")).unwrap_or_default();
        String::from_utf8_lossy(&versions)
            .lines()
            .any(|l| l.starts_with("PI_RUKAS_FOLLOW="))
            && executable(&self.host.home.join("sandbox/build.sh"))
    }

    fn rukas_step(&self, flag: &str) -> i32 {
        let build = self.host.home.join("sandbox/build.sh");
        let (rc, said) = merged(timed(BUILD_LIMIT, &build).arg(flag));
        echo(trimmed(&said));
        if rc == 124 {
            tell(&format!(
                "pi-rukas: the build gave no answer in {BUILD_LIMIT}s"
            ));
        }
        rc
    }

    /// The host's clone of pi-rukas lags the image whenever the followed commit
    /// moved, and only bootstrap.sh user moves it. Not a step: it fetches from
    /// the network. Nothing is decided on a missing answer: no image, no label,
    /// no clone is no evidence the clone is behind.
    fn rukas_later(&self, tree: &str) {
        let mut cmd = Command::new("docker");
        cmd.args(["image", "inspect", "--format"])
            .arg("{{index .Config.Labels \"tehas.rukas\"}}")
            .arg(&self.host.image);
        let image = call::read(cmd, Duration::from_secs(COMPOSE_LIMIT.into())).printed();
        let image = image.unwrap_or_default();
        if image.is_empty() || image.contains("No such image") {
            return;
        }
        let (rc, clone) = output(
            git_call::git(At::Checkout(&self.host.home.join("repos/pi-rukas")))
                .args(["rev-parse", "HEAD"])
                .stderr(Stdio::null()),
        );
        if rc != 0 || clone.is_empty() || clone == image {
            return;
        }
        let short: String = image.chars().take(7).collect();
        say(&format!("later: {tree}/bootstrap.sh user   (pi-rukas moved to {short}; until it runs, --check says Dependencies: NOT OK)"));
    }
}

/// What an update says at its end on a host whose own line holds it to the
/// pi-rukas line `line`, older than the one this version follows.
fn stays_line(line: &str) -> String {
    let now = LINES.follow.trim_start_matches("release:");
    format!("pi-rukas: PI_RUKAS_FOLLOW=release:{line} in instance.env keeps this host on pi-rukas {line}, while the manual speaks of {now}: before 3.3 lean takes back the test files that a run writes, and before 3.2 no merge-paused ticket stops a merge. Take the line out to follow {now}, and run tehas update again")
}

/// The status of a run install.sh did not finish. In check mode nothing was
/// meant to run: its answer is its report.
fn install_failed(run: &Run, plan: &Plan, rc: i32, out: &str, unknown: &[String]) -> u8 {
    let check = plan.mode == Mode::Check;
    run.warn_unknown(unknown);
    if rc == 124 {
        if check {
            tell(&format!("install: install.sh --check gave no answer in {INSTALL_LIMIT}s and was stopped; it changes nothing, so nothing was installed."));
        } else {
            tell(&format!("install: install.sh gave no answer in {INSTALL_LIMIT}s and was stopped; what it had copied is installed, and any follow-up it recorded in {} is still owed.", run.file));
        }
        return 1;
    }
    let (to_update, not_to_fix) = (
        check && found_to_update(out),
        check && found_not_to_fix(out),
    );
    if check {
        if to_update {
            tell("install: install.sh --check found something to update");
        }
        if not_to_fix {
            tell("install: install.sh --check found something tehas update does not fix; its lines above say what");
        }
        if !to_update && !not_to_fix {
            tell(&format!("install: install.sh --check exited {rc}"));
        }
    } else {
        tell(&format!(
            "install: install.sh exited {rc}; no follow-up was run"
        ));
    }
    // The statuses install.sh documents. Anything else is a step that failed:
    // bash answers 126 or 127 when the file lost its exec bit. Something to
    // update is the answer of --check; a fault an update does not fix is not.
    // 69 is install.sh stopped on the carry: it says so itself, and no unit
    // was started, so the status stands.
    if rc == 78 {
        exit::SETTINGS
    } else if rc == 69 {
        69
    } else if rc == 1 && to_update && !not_to_fix {
        exit::NO
    } else {
        exit::FAILED
    }
}

/// The one place the drained state is turned into words: the line `tehas update`
/// ends with, the line a shell test compares it against, and the `later:` the
/// manual names.
pub(super) const DRAINED_LINE: &str =
    "the factory is drained: tehas limit clear starts the factory, and this version has run no cycle yet";

/// The line a drained factory is left with when its cycle token cannot push.
pub(super) const STAYS_DRAINED_LINE: &str =
    "the factory stays drained: every cycle would stop at the sandbox's push check; fix the app, run tehas update --check, then tehas limit clear";

/// The line a factory that runs is left with when its cycle token cannot push.
pub(super) const NOT_DRAINED_LINE: &str =
    "the factory is not drained: each start stops at the sandbox's push check until the token can push; tehas drain holds it";

/// A real run proves the app's cycle token can push before the factory starts
/// work on this version (src/update/push.rs). Whether it can.
fn cycle_token_pushes(host: &Host) -> bool {
    let Some(tree) = push::product(&host.home) else {
        return true;
    };
    let proof = push::prove(&host.home, &tree, &mut push::Real);
    let lines = push::lines(&proof, &push::repo(), crate::github::names_upstream());
    if proof.starts() {
        lines.iter().for_each(|l| say(l));
    } else {
        lines.iter().for_each(|l| tell(l));
    }
    proof.starts()
}

/// What --check exits with. build.sh --check exits 3 when the commit moved;
/// any other failure of it is a check that failed, not something to update.
fn check_status(found: bool, build: Option<i32>) -> u8 {
    match build {
        Some(0) | None if found => exit::NO,
        Some(0) | None => exit::OK,
        Some(3) => exit::NO,
        Some(78) => exit::SETTINGS,
        Some(_) => exit::FAILED,
    }
}

fn names_unit(line: &str, unit: &str) -> bool {
    let words = steps::words(line);
    words.first() == Some(&"units") && words.contains(&unit)
}

/// The dispatch timer's drop-in brought in line with TEHAS_POLL_SECS, which
/// the load checked. A drop-in that changed asks for the timer's units step,
/// so a restart that fails stays owed.
fn poll_interval() -> Result<Option<String>, String> {
    let units = poll_timer::user_units().ok_or("HOME is not set")?;
    let value = std::env::var(poll_timer::SETTING).ok();
    let change = poll_timer::sync(&units, value.as_deref())?;
    match change {
        poll_timer::Change::Same => return Ok(None),
        poll_timer::Change::Written => say(&format!(
            "update: {} polls every {} s",
            poll_timer::TIMER,
            value.unwrap_or_default()
        )),
        poll_timer::Change::Removed => say(&format!(
            "update: {} polls every {} s again",
            poll_timer::TIMER,
            poll_timer::DEFAULT
        )),
    }
    Ok(Some(format!("units {}", poll_timer::TIMER)))
}

/// The follow-ups of a run: the lines install.sh printed and the ones its record
/// holds, which are not the same list, since a run that died partway records
/// what it copied and prints no report. `owed` is root's step out of that text:
/// it is said after the last of them, and left there for the caller when one
/// of them stopped the run.
fn follow_ups(
    run: &mut Run,
    plan: &Plan,
    out: &str,
    fetch: &crate::ListFetch,
    check: &crate::ListCheck,
    owed: &mut Option<String>,
) -> u8 {
    let mut given: Vec<String> = Vec::new();
    let mut add = |line: &str| {
        let Some(line) = steps::current(line) else {
            return;
        };
        if !line.is_empty() && !given.contains(&line) {
            given.push(line);
        }
    };
    next_lines(out).for_each(&mut add);
    let Ok(record) = read_record(&run.host.home) else {
        tell("update: the follow-up record is there but cannot be read; no follow-up was run, and what install.sh copied stays installed");
        return 1;
    };
    record.iter().for_each(|line| add(line));

    let (mut asked, unknown): (Vec<String>, Vec<String>) =
        given.into_iter().partition(|line| steps::valid(line));
    run.warn_unknown(&unknown);

    if plan.mode == Mode::Check {
        // Nothing was merged, installed, built or started. What is left to do is
        // the checkout moving, and any step an earlier run never finished.
        let found = plan.found || !plan.leftover.is_empty() || !unknown.is_empty();
        let build = run.follows_rukas().then(|| run.rukas_step("--check"));
        return check_status(found, build);
    }

    if plan.mode == Mode::Update {
        match poll_interval() {
            Ok(Some(line)) if !asked.iter().any(|l| names_unit(l, poll_timer::TIMER)) => {
                asked.push(line);
            }
            Ok(_) => {}
            Err(why) => {
                tell(&format!(
                    "update: {why}; the dispatch timer was left as it was"
                ));
                return exit::SETTINGS;
            }
        }
    }
    let mut steps = sorted(&asked);
    if plan.reused {
        steps.retain(|line| steps::step_id(line.split(' ').next().unwrap_or("")) != "sandbox");
        run.built = true;
    }
    let mut status = u8::from(!unknown.is_empty());
    // The id on record before the follow-ups run: the steps start the
    // units that ask the new program for its first token, and from this
    // head every mint is held to the record. The gate of the FIRST
    // upgrade ran in the old program, which knew nothing of the record,
    // so the new program puts the id on record here, in the run that
    // owns the state, before anything of it comes up. A no-answer says
    // itself in one line and the run goes on; the stop is the store
    // refusing the record outright (tehas-app/tehas-factory#5226).
    if status == 0 && plan.mode == Mode::Update {
        if let Err(line) = crate::setup::record_the_project_pin() {
            tell(&format!("update: {line}"));
            return 1;
        }
    }
    if !run.write_pending(&steps, &unknown) {
        return 1;
    }
    let mut ran = 0;
    for step in &steps {
        if !run.step(step) {
            status = 1;
            break;
        }
        ran += 1;
        if !run.write_pending(&steps[ran..], &unknown) {
            status = 1;
            break;
        }
    }
    if plan.mode == Mode::Update {
        leftovers::retired_dirs(&run.host.home)
            .iter()
            .for_each(|l| say(l));
    }
    // A refused plugin is skipped, not fatal: the rest of the update goes
    // on, and it exits 1 at the end.
    let plugins_refused = plan.mode == Mode::Update && ran == steps.len() && {
        let said = crate::plugin::update_step(&run.host.home, fetch, check);
        said.lines.iter().for_each(|l| say(l));
        said.refused
    };
    if ran < steps.len() {
        tell(&format!(
            "update: {} of {} follow-up(s) are not done, recorded in {}; tehas update runs them again",
            steps.len() - ran,
            steps.len(),
            run.file
        ));
    }
    // --pending asked no remote anything, so a head it did not ask about is not
    // something it can be said to have missed.
    if plan.mode != Mode::Pending
        && status == 0
        && !run.built
        && run.follows_rukas()
        && run.rukas_step("--if-moved") != 0
    {
        tell("pi-rukas: the image was not moved to the commit versions.env follows; tehas update tries again");
        status = 1;
    }
    if status == 0 && plan.mode == Mode::Update && run.follows_rukas() && !asked_for_bootstrap(out)
    {
        run.rukas_later(&plan.tree);
    }
    if status == 0 && plan.mode == Mode::Update {
        // The line asks only the five files of this account, so no feature
        // switch gates it: since 2.2 every factory needs the adapter host,
        // and the plugins switch speaks of third party plugins.
        if let Some(line) = plugins_later_in(out, Path::new(&plan.tree), &|name| {
            std::env::var(name).unwrap_or_default()
        }) {
            *owed = Some(line);
        }
    }
    if status == 0 && plan.from == "release" {
        release::keep(run.host);
    }
    if status != 0 || plan.mode != Mode::Update {
        return status;
    }
    if let Some(step) = owed.take() {
        say(&step);
    }
    if let Some(line) = release::instance_follow().as_deref().and_then(stays_on) {
        say(&stays_line(line));
    }
    // The last line of a real update: a version installed into a factory that
    // `tehas drain` stopped is installed but never proven, because nothing
    // starts while the drain holds. --check and --pending say nothing new.
    let drained = crate::holds::home_drained(&run.host.home);
    if !cycle_token_pushes(run.host) {
        tell(if drained {
            STAYS_DRAINED_LINE
        } else {
            NOT_DRAINED_LINE
        });
        return 1;
    }
    if drained {
        say(DRAINED_LINE);
    }
    u8::from(plugins_refused)
}

/// The owed steps of these ids, run as tehas update runs them and in its
/// order, each taken off the record once it ran. tehas setup runs with this
/// the follow-ups its install recorded that it does not do itself. An
/// unreadable record runs nothing: read_record said so, and tehas update
/// reports it. Err names the step that failed, which stays owed with the
/// ones after it.
pub(crate) fn run_owed(home: &Path, ids: &[&str]) -> Result<(), String> {
    let host = Host {
        home: home.to_path_buf(),
        image: String::new(),
        from: String::new(),
    };
    let mut run = Run {
        host: &host,
        file: record_file(home).display().to_string(),
        built: false,
    };
    let Ok(owed) = read_record(home) else {
        return Ok(());
    };
    let picked = sorted(&owed)
        .into_iter()
        .filter(|l| ids.iter().any(|id| steps::is_id(l, id)) && steps::valid(l));
    for line in picked {
        if !run.step(&line) {
            return Err(format!(
                "the follow-up \"{line}\" did not finish; it stays owed in {}, and tehas update --pending runs it",
                run.file
            ));
        }
        if steps::take_off(home, |l| l == line).is_err() {
            return Err(format!(
                "the follow-up \"{line}\" ran but could not be taken off {}",
                run.file
            ));
        }
    }
    Ok(())
}

/// `console update finish --plan <file> --install-out <file> --install-err
/// <file> --install-rc <n>`, by the console install.sh left. --pending runs no
/// install.sh, so of those it gives only the plan. `fetch` and `check` carry
/// the signed vetted list: the caller brings the network and the verifier,
/// as it does for the rest of the update. Exit: the status of the run.
pub fn main(given: &[String], fetch: &crate::ListFetch, check: &crate::ListCheck) -> u8 {
    let (mut file, mut out, mut err, mut rc) = (None, None, None, None);
    let mut words = given.iter();
    while let Some(word) = words.next() {
        let slot = match word.as_str() {
            "--plan" => &mut file,
            "--install-out" => &mut out,
            "--install-err" => &mut err,
            "--install-rc" => &mut rc,
            _ => {
                tell(&format!("console update finish: unknown argument: {word}"));
                return 64;
            }
        };
        *slot = words.next().map(String::as_str);
    }
    let Some(plan) = file.and_then(|f| Plan::read(Path::new(f))) else {
        tell("console update finish: --plan names no plan");
        return 64;
    };
    let host = match host_or_refuse() {
        Ok(host) => host,
        Err(rc) => return rc,
    };
    let mut run = Run {
        host: &host,
        file: record_file(&host.home).display().to_string(),
        built: false,
    };
    if plan.mode == Mode::Pending {
        // --pending runs the follow-ups without install.sh, and the carry
        // of the old control issue belongs to the script: it had to have
        // its one before a follow-up may restart a unit.
        if let Some(words) = super::carry::pending_gate(&host.home) {
            tell(&words);
            return 69;
        }
        let lines: String = plan
            .leftover
            .iter()
            .map(|l| format!("next: {l}\n"))
            .collect();
        return follow_ups(&mut run, &plan, trimmed(&lines), fetch, check, &mut None);
    }
    let rc: i32 = rc.and_then(|n| n.parse().ok()).unwrap_or(1);
    let raw = out.and_then(|f| fs::read(f).ok()).unwrap_or_default();
    let shown = report(&raw);
    // A run that stops here has nothing after its text.
    let (shown, mut owed) = match rc {
        0 => root_step_apart(&shown),
        _ => (shown, None),
    };
    let _ = io::stdout().write_all(&shown);
    if let Some(words) = err.and_then(|f| fs::read(f).ok()) {
        let _ = io::stderr().write_all(&words);
    }
    let text = String::from_utf8_lossy(&raw);
    let text = trimmed(&text);
    if rc != 0 {
        let unknown = plan.unknown.clone();
        return install_failed(&run, &plan, rc, text, &unknown);
    }
    let status = follow_ups(&mut run, &plan, text, fetch, check, &mut owed);
    if let Some(step) = owed {
        say(&step);
    }
    status
}

#[cfg(test)]
mod tests {
    use super::super::testing::dir;
    use super::*;

    /// The record of the project and the paying of the owed mark stand
    /// called where their roads run: the update records the id before
    /// its follow ups start anything, the poll start records the owed id
    /// before its first mint. Each call is counted outside the test
    /// module, since this law's own words carry their names; take
    /// either call away and this law falls where it stands (#5226).
    #[test]
    fn the_record_and_the_owed_mark_are_called_where_the_roads_run() {
        // The file without its test module: what stands there is law
        // text, not the road the law reads.
        let outside_tests = |path: &std::path::Path| -> String {
            tehas_core::testing::product_code(&std::fs::read_to_string(path).unwrap())
        };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let here = outside_tests(&root.join("src/update/finish.rs"));
        assert!(
            here.contains("record_the_project_pin()"),
            "the update stopped recording the id of the project before its follow ups"
        );
        let run = outside_tests(&root.join("../src/run.rs"));
        assert!(
            run.contains("record_the_owed_pin()"),
            "the poll start stopped paying the mark of the owed pin"
        );
    }

    #[test]
    fn setup_runs_only_the_owed_steps_it_names_and_a_failed_one_stays_owed() {
        let d = dir("run-owed");
        let home = d.0.path();
        steps::record_lines(
            home,
            &["sandbox".to_string(), "docs --force-recreate".to_string()],
        )
        .unwrap();
        // Nothing of these ids is owed: nothing runs and the record stays.
        assert_eq!(run_owed(home, &["units", "edge"]), Ok(()));
        // No docs compose file is installed, so the step fails before it
        // asks Docker anything, and its line stays.
        let failed = run_owed(home, &["docs"]).unwrap_err();
        assert!(failed.contains("docs --force-recreate"));
        assert_eq!(
            read_record(home).unwrap(),
            vec!["sandbox".to_string(), "docs --force-recreate".to_string()]
        );
    }

    #[test]
    fn a_failed_build_check_is_no_answer_that_something_moved() {
        assert_eq!(check_status(false, None), exit::OK);
        assert_eq!(check_status(true, None), exit::NO);
        assert_eq!(check_status(false, Some(0)), exit::OK);
        assert_eq!(check_status(true, Some(0)), exit::NO);
        assert_eq!(check_status(false, Some(3)), exit::NO);
        for found in [false, true] {
            assert_eq!(check_status(found, Some(1)), exit::FAILED);
            assert_eq!(check_status(found, Some(124)), exit::FAILED);
            assert_eq!(check_status(found, Some(78)), exit::SETTINGS);
        }
    }

    #[test]
    fn the_script_and_this_console_agree() {
        let script = include_str!("../../../../libexec/update");
        assert!(script.contains(r#"exec "$console" update run "$console" "$@""#));
    }

    /// The five files a complete plugins run writes for a person under
    /// their own home, as bootstrap.sh writes them.
    fn all_five(d: &super::super::testing::Dir) {
        for caller in PLUGIN_CALLERS {
            d.file(
                format!("home/.config/systemd/user/{caller}.d/tehas-adapter.conf"),
                "marked\n",
            );
        }
        d.file("home/.config/tehas/adapter-sock.env", "marked\n");
    }

    /// The environment of a run as its own settings give it.
    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> String {
        let given: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name: &str| {
            given
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        }
    }

    #[test]
    fn nothing_written_at_all_is_said_and_carries_the_repo_of_the_settings() {
        let d = dir("plugins-owed");
        let home = d.0.join("home");
        let get = env_of(&[
            ("HOME", home.to_str().unwrap()),
            ("USER", "boss"),
            ("TEHAS_REPO", "tehas-app/tehas-factory"),
        ]);
        let said = plugins_later_in("", &d.0, &get).unwrap();
        assert!(said.starts_with("later: "), "{said}");
        assert!(
            said.contains(
                " && sudo /opt/tehas/bootstrap.sh plugins boss --repo tehas-app/tehas-factory\n"
            ),
            "{said}"
        );
        // The five files of the account are the whole question: none
        // stands, all five are named, and no unit of the host was read.
        for want in [
            "tehas-dispatch",
            "tehas-cycle@",
            "tehas-mcp",
            "tehas-plugin-gate",
            SOCKET_FILE,
        ] {
            assert!(said.contains(want), "the missing {want} is named: {said}");
        }
    }

    #[test]
    fn one_missing_file_of_the_five_is_said_and_named() {
        let d = dir("plugins-one-missing");
        all_five(&d);
        std::fs::remove_file(
            d.0.join("home/.config/systemd/user/tehas-mcp.service.d/tehas-adapter.conf"),
        )
        .unwrap();
        let said = plugins_later(&d.0.join("home"), "  sudo it").unwrap();
        assert!(
            said.contains("tehas-mcp"),
            "the missing one is named: {said}"
        );
        assert!(
            !said.contains("tehas-dispatch"),
            "the standing files are not named: {said}"
        );
        // A plugins run that died halfway leaves the callers after it
        // without their way: the last one missing is said too.
        std::fs::remove_file(
            d.0.join("home/.config/systemd/user/tehas-plugin-gate.service.d/tehas-adapter.conf"),
        )
        .unwrap();
        let said = plugins_later(&d.0.join("home"), "  sudo it").unwrap();
        assert!(said.contains("tehas-mcp") && said.contains("tehas-plugin-gate"));
    }

    #[test]
    fn the_socket_file_alone_missing_is_said() {
        let d = dir("plugins-socket-missing");
        all_five(&d);
        std::fs::remove_file(d.0.join("home/.config/tehas/adapter-sock.env")).unwrap();
        let said = plugins_later(&d.0.join("home"), "  sudo it").unwrap();
        assert!(
            said.contains(SOCKET_FILE),
            "the missing socket file is named: {said}"
        );
        assert!(
            !said.contains("tehas-dispatch"),
            "the standing drop ins are not named: {said}"
        );
    }

    #[test]
    fn all_five_files_of_the_account_ask_nothing() {
        let d = dir("plugins-complete");
        all_five(&d);
        assert_eq!(plugins_later(&d.0.join("home"), "  sudo it"), None);
    }

    #[test]
    fn the_plugins_switch_of_off_silences_nothing() {
        let d = dir("plugins-switch-off");
        let home = d.0.join("home");
        // The switch speaks of third party plugins and is off by default;
        // the line asks only the account's files and is said with it off.
        let get = env_of(&[
            ("HOME", home.to_str().unwrap()),
            ("USER", "boss"),
            ("TEHAS_PLUGIN", "off"),
        ]);
        let said = plugins_later_in("", &d.0, &get).unwrap();
        assert!(
            said.contains("tehas-dispatch"),
            "the line is said with the switch off: {said}"
        );
    }

    /// A folder made unreadable by a law, opened again when the law is
    /// done: the mode of 0o000 stands no removal of the test's own folder,
    /// and a guard answering in `Drop` puts it back on the way out of an
    /// assertion that falls too, leaving the temporary directory empty.
    struct ReadableAgain(std::path::PathBuf);

    impl Drop for ReadableAgain {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
    }

    #[test]
    fn a_folder_that_cannot_be_read_answers_as_a_missing_file() {
        let d = dir("plugins-unreadable");
        all_five(&d);
        let held = d.0.join("home/.config/systemd/user/tehas-cycle@.service.d");
        std::fs::set_permissions(&held, std::fs::Permissions::from_mode(0o000)).unwrap();
        let _back = ReadableAgain(held);
        let said = plugins_later(&d.0.join("home"), "  sudo it").unwrap();
        assert!(
            said.contains("tehas-cycle@"),
            "the unreadable one is named: {said}"
        );
    }

    #[test]
    fn no_repository_setting_carries_no_repo_option() {
        let d = dir("plugins-no-repo");
        let home = d.0.join("home");
        let get = env_of(&[("HOME", home.to_str().unwrap()), ("USER", "boss")]);
        let said = plugins_later_in("", &d.0, &get).unwrap();
        assert!(
            said.contains(" && sudo /opt/tehas/bootstrap.sh plugins boss\n"),
            "the bare command: {said}"
        );
        assert!(!said.contains("--repo"), "no setting, no option: {said}");
    }

    #[test]
    fn roots_step_is_taken_out_of_install_shs_text_whole_and_nothing_else_is() {
        let step =
            format!("later: the unit, {PLUGINS_RUN}; x. Root's step:\n  sudo one\n  then two");
        let text = format!("installed: a\n{step}\nlater: b\n  of b\n");
        let (rest, said) = root_step_apart(text.as_bytes());
        assert_eq!(
            String::from_utf8(rest).unwrap(),
            "installed: a\nlater: b\n  of b\n"
        );
        assert_eq!(said, Some(step));
        let none = b"later: b\n  of b\n";
        assert_eq!(root_step_apart(none), (none.to_vec(), None));
    }

    #[test]
    fn the_step_install_sh_said_is_not_said_again() {
        let script = include_str!("../../../../install.sh");
        let d = dir("plugins-once");
        let get = env_of(&[("HOME", d.0.join("home").to_str().unwrap())]);
        assert!(plugins_later_in("later: x", &d.0, &get).is_some());
        let said = script
            .lines()
            .find(|l| l.contains("echo \"later: the adapter host's unit"));
        assert_eq!(plugins_later_in(said.unwrap(), &d.0, &get), None);
    }

    #[test]
    fn the_drained_line_names_the_command_that_frees_the_factory() {
        assert!(DRAINED_LINE.starts_with("the factory is drained: "));
        assert!(DRAINED_LINE.contains("tehas limit clear"));
        // The line says the new version has run nothing yet.
        assert!(DRAINED_LINE.contains("this version has run no cycle yet"));
    }

    #[test]
    fn a_token_that_cannot_push_leaves_a_drained_factory_drained_and_says_so() {
        assert!(STAYS_DRAINED_LINE.starts_with("the factory stays drained: "));
        assert!(STAYS_DRAINED_LINE.ends_with("then tehas limit clear"));
        assert!(NOT_DRAINED_LINE.contains("tehas drain"));
    }

    /// The bytes at the name every reader of the drained state opens.
    fn limit_at(home: &Path, doc: &str) {
        let file = home.join(crate::holds::LIMIT_FILE);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, doc).unwrap();
    }

    #[test]
    fn only_the_limit_of_a_drain_is_read_as_drained() {
        let d = dir("drained");
        let home = d.0.path();
        // Nothing at the name is no drain.
        assert!(!crate::holds::home_drained(home));
        // What tehas drain writes, and the same limit with a future `until`: a
        // clock which has not run out ends no drain.
        limit_at(
            home,
            r#"{"v":1,"cycles":0,"plan":false,"until":null,"reason":"draining"}"#,
        );
        assert!(crate::holds::home_drained(home));
        limit_at(
            home,
            r#"{"v":1,"cycles":0,"plan":false,"until":"2036-01-01T00:00:00Z"}"#,
        );
        assert!(crate::holds::home_drained(home));
        // A limit that lets a cycle run, and one whose clock has run out.
        for not in [
            r#"{"v":1,"cycles":1,"plan":false,"until":null}"#,
            r#"{"v":1,"cycles":0,"plan":true,"until":null}"#,
            r#"{"v":1,"cycles":0,"plan":false,"until":"2000-01-01T00:00:00Z"}"#,
            r#"not json"#,
        ] {
            limit_at(home, not);
            assert!(!crate::holds::home_drained(home), "{not} read as drained");
        }
    }

    #[test]
    fn a_check_line_is_read_by_its_label_and_its_word() {
        assert!(says(
            "Installed:    DRIFT (1 files)",
            "Installed:",
            &["DRIFT"]
        ));
        assert!(!says("Installed:DRIFT", "Installed:", &["DRIFT"]));
        assert!(!says("  Installed:    DRIFT", "Installed:", &["DRIFT"]));
        assert!(found_to_update("x\nFollow-ups:   NOT DONE (1)\n"));
        assert!(!found_to_update("Installed:    OK\n"));
        assert!(found_to_update(
            "Sandbox:      BEHIND (the image runs pi-rukas v0.14.53, the host follows v0.14.54; tehas update builds it)\n"
        ));
        for line in [
            "Dependencies: NOT OK",
            "Slice:        MISSING (sudo)",
            "Slice:        DIFFERS (sudo)",
            "Login:        NOT CURRENT",
            "Tests:        FAILED",
            "Cycle token:  CANNOT PUSH (a[bot] was refused a dry-run push to origin)",
        ] {
            assert!(found_not_to_fix(line), "{line}");
            assert!(!found_to_update(line), "{line}");
        }
        assert!(!found_not_to_fix("Dependencies: OK\nSlice:        OK\n"));
        assert!(!found_not_to_fix(
            "Cycle token:  OK (a[bot] can push to origin)"
        ));
    }

    #[test]
    fn what_install_sh_printed_is_shown_but_a_follow_up_line() {
        assert_eq!(
            report(b"installed: a\nnext: sandbox\n\nlater: b\nnext:x\n\n"),
            b"installed: a\n\nlater: b\n"
        );
        assert_eq!(report(b"\n\n"), b"");
        assert_eq!(report(b""), b"");
    }

    #[test]
    fn only_a_line_of_next_and_a_space_is_a_follow_up() {
        let out = "next: sandbox\nnext:x\n next: y\nnext: docs --force-recreate";
        assert_eq!(
            next_lines(out).collect::<Vec<_>>(),
            ["sandbox", "docs --force-recreate"]
        );
    }

    #[test]
    fn the_later_line_is_recognised_whatever_it_names() {
        assert!(asked_for_bootstrap(
            "later: /x/bootstrap.sh user   (versions.env changed)"
        ));
        assert!(!asked_for_bootstrap("bootstrap.sh user\nlater: y"));
        assert!(!asked_for_bootstrap("installed: x"));
    }

    #[test]
    fn the_word_lists_keep_the_family_of_active_apart_from_the_rest() {
        for word in [
            "active",
            "activating",
            "reloading",
            "refreshing",
            "maintenance",
            "deactivating",
        ] {
            assert!(ACTIVE.contains(&word));
        }
        for word in ["inactive", "failed", "unknown"] {
            assert!(NOT_ACTIVE.contains(&word));
        }
        assert!(!ACTIVE.contains(&"systemd is not running"));
        assert!(!NOT_ACTIVE.contains(&""));
    }
}
