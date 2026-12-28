//! The recipe of a service container (IND-B65): one service container at
//! its fixed address on the bridge, its packages, user, directories, files,
//! program, unit and sandbox, applied under a digest, with the workshop
//! asked what it serves. A service's names, words and ports are the
//! [`Recipe`] the calls take, so the steps, the argv and the messages have
//! one owner here. The annex recipe (`annex.rs`) is a thin call over it.

use std::net::Ipv4Addr;
use std::path::Path;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::machine::{self, Built, in_root, root, unless};
use crate::workshop::{Put, SERVED_BY, ServedBy, Stop, strings, word};
use argv_owners::{systemd_argv, systemd_argv_no_unit};
use provision::create::{MachineAct, Runner, Step, run_steps};
use provision::layout::{Layout, Loaded};
use provision::{Image, Kind, MachineSpec, Machines, Run, Secret, Service, Size, Target};
use settings::bridge::ANNEXES_PORT;

/// The shortest key the workshop takes from a service: the settings'
/// one minimum for a key that cannot be guessed.
pub(crate) const KEY_MIN: usize = settings::GATEWAY_KEY_MIN;

/// A host with `kernel.apparmor_restrict_unprivileged_userns` gives systemd's
/// helpers a stacked label, and the profile Incus writes for a container
/// without nesting denies its own processes signals and reads across it. The
/// boot then never ends: PID 1's helpers cannot be killed, and the image's
/// generator cannot read PID 1's environment. These two rules are all it
/// needs, and they reach no further than what the container's processes can
/// see. Nesting boots it too, but gives far more.
const BOOTS: &str = "signal (send) peer=**,\nptrace (read) peer=**,";
const BOOTED_SH: &str = "until s=\"$(systemctl is-system-running 2>/dev/null)\"; \
    [ \"$s\" = running ] || [ \"$s\" = degraded ]; do sleep 1; done";
const BOOT_WAIT: &str = "180";
/// The filter that keeps the container at its address, as a refusal names
/// it to set by hand: Caddy trusts it.
const FILTERED: &str = "security.ipv4_filtering=true";

/// How often the wait for a service's answer asks again, two seconds apart.
pub const ANSWER_RETRIES: u16 = 15;

/// What a service has of its own, passed whole: names, paths, words and
/// the units table. Every message the recipe completes says the words as
/// this service's own file gives them, so nothing here rewords a refusal.
pub(crate) struct Recipe<'a> {
    pub service: Service,
    /// What the service is called in a sentence a person reads.
    pub guide: &'a str,
    pub user: &'a str,
    /// The service's state directory, and the mode it is made with: Obeya
    /// keeps its own 0700.
    pub state: &'a str,
    pub state_mode: &'a str,
    /// What the service reads and cannot write: root's, read through its
    /// group.
    pub settings_dir: &'a str,
    pub config: &'a str,
    pub secrets: &'a str,
    pub key_file: &'a str,
    /// The variable the unit's environment reads its key from.
    pub key_env: &'a str,
    /// Whether the service is handed the millwright's gateway key: Obeya
    /// calls the models with it, and no other annex is given it.
    pub millwrights_gateway: bool,
    /// How the service's key is named in a refusal, as its own file says it.
    pub key_words: &'a str,
    /// The program as its release holds it, and as the container has it.
    pub program: &'a str,
    pub installed: &'a str,
    pub unit: &'a str,
    pub drop_ins: &'a str,
    pub status_sh: &'a str,
    /// The packages the container gets, the probe that says they are there,
    /// and the step name that says what the install brings.
    pub packages: &'a [&'a str],
    pub has_packages: &'a str,
    pub install_words: &'a str,
    /// The useradd step name, and the enable, restart, answer and turn-off
    /// step names, whole.
    pub user_words: &'a str,
    pub enable_words: &'a str,
    pub restart_words: &'a str,
    pub answer_words: &'a str,
    pub turn_off_words: &'a str,
    /// What the container is called in the address refusals, as its own
    /// file says it: "Obeya's container".
    pub container_words: &'a str,
    /// The whole refusal of a service that did not run under its sandbox.
    pub no_sandbox_words: &'a str,
    /// What the service's files and program say when nothing changed.
    pub applied_words: &'a str,
    /// The workshop's served route and the header that carries the key.
    pub served_route: &'a str,
    pub header: &'a str,
    /// The annex name the ask names itself with in the annex name header,
    /// as the door asks of an annex's routes (#2261); None for a service
    /// that is no annex.
    pub names_itself: Option<&'a str>,
    /// The workshop's half of the names check, in the service's own words.
    pub workshop_calls_words: &'a str,
    pub workshop_needed_words: &'a str,
}

/// A directory only root writes and the service's group reads.
fn root_dir(r: &Recipe, path: &str, group: &str, mode: &str) -> Built<Step> {
    machine::dir_of(r.service, "root", group, path, mode)
}

/// The container, its packages, its user and its directories: no shell for
/// its user, and no setuid file left outside the service's own directory.
pub(crate) fn container_steps(r: &Recipe, image: &str, address: Ipv4Addr) -> Built<Vec<Step>> {
    let on = r.service;
    let pinned = machine::pinned(address);
    let spec = MachineSpec {
        image: Image::new(image).map_err(|e| e.to_string())?,
        size: Size::new(1, 1024).map_err(|e| e.to_string())?,
        apparmor: Some(BOOTS.to_owned()),
        nic: pinned,
        kind: match on {
            Service::Annex(_) => Kind::Annex,
            Service::Workshop | Service::Obeya => Kind::Service,
        },
    };
    let mut steps = machine::isolated_steps(on, spec)?;
    // Both, on every run: a filter turned off by hand would let the
    // container take another address, and Caddy trusts this one.
    let fix = |act| {
        Step::machine("fix its address on the bridge", on.name(), act)
            .unless_nic(on.name(), Some(pinned))
    };
    match on {
        // Launched, and not started yet: one that was stopped for good has no
        // card, or another slot's address, and never runs on the profile's.
        Service::Annex(_) => steps.insert(1, fix(MachineAct::PlugIn(pinned))),
        Service::Workshop | Service::Obeya => steps.push(fix(MachineAct::SetNic(pinned))),
    }
    let has = root(&["sh", "-c", r.has_packages])?;
    steps.extend([
        in_root(
            "wait for the boot to end",
            on,
            &["timeout", BOOT_WAIT, "sh", "-c", BOOTED_SH],
        )?,
        unless(machine::apt_update(on)?, on, has.clone()),
        unless(
            machine::apt_install(r.install_words, on, r.packages)?,
            on,
            has,
        ),
        in_root(
            "leave no setuid file in the container",
            on,
            &[
                "find", "/", "-xdev", "-path", r.state, "-prune", "-o", "-type", "f", "-perm",
                "/6000", "-exec", "chmod", "ug-s", "{}", "+",
            ],
        )?,
        unless(
            in_root(
                r.user_words,
                on,
                &[
                    "useradd",
                    "--system",
                    "--home-dir",
                    r.state,
                    "--no-create-home",
                    "--shell",
                    "/usr/sbin/nologin",
                    r.user,
                ],
            )?,
            on,
            root(&["id", "-u", r.user])?,
        ),
        machine::dir_in(on, r.user, r.state, r.state_mode)?,
        root_dir(r, r.settings_dir, r.user, "0750")?,
        root_dir(r, r.secrets, r.user, "0750")?,
    ]);
    Ok(steps)
}

/// `p`, root's, read through the service's group.
pub(crate) fn put_read(r: &Recipe, p: &Put) -> Built<Step> {
    machine::put_read(r.service, p, r.user)
}

fn secret_name<'a>(r: &Recipe, path: &'a str) -> Option<&'a str> {
    path.strip_prefix(r.secrets)?.strip_prefix('/')
}

/// `find` over the secrets, leaving those in `puts`.
fn drop_old_secrets(r: &Recipe, puts: &[Put]) -> Built<Step> {
    let mut cmd = vec!["find", r.secrets, "-mindepth", "1", "-maxdepth", "1"];
    for name in puts.iter().filter_map(|p| secret_name(r, &p.path)) {
        cmd.extend(["!", "-name", name]);
    }
    cmd.push("-delete");
    in_root("remove the secrets the settings dropped", r.service, &cmd)
}

/// The secrets, the key, the config, the program and the unit, up to
/// systemd reading it, each put by a rename.
pub(crate) fn steps(r: &Recipe, bin: &Path, puts: &[Put]) -> Built<Vec<Step>> {
    let on = r.service;
    let ap = applied(r);
    let mut steps = vec![in_root(
        "forget what the last run applied",
        on,
        &["rm", "-f", &ap],
    )?];
    let (units, files): (Vec<&Put>, Vec<&Put>) = puts
        .iter()
        .partition(|p| p.path.starts_with("/etc/systemd/"));
    for p in files {
        steps.push(put_read(r, p)?);
    }
    steps.push(machine::install(on, bin, r.program, r.installed)?);
    steps.push(root_dir(r, r.drop_ins, "root", "0755")?);
    for p in units {
        steps.push(machine::put_in(on, p)?);
    }
    steps.push(in_root(
        "systemd: read the unit",
        on,
        &systemd_argv_no_unit("daemon-reload", &[]),
    )?);
    Ok(steps)
}

/// Exits 0 on the host once the service answers, asked again `retries` times.
/// Any status is an answer: the service is up and serving.
pub(crate) fn answers_sh(address: Ipv4Addr, port: u16, retries: u16) -> String {
    let url = format!("http://{address}:{port}/");
    format!(
        "test \"$(curl -q -sS --max-time 5 --retry {retries} --retry-connrefused --retry-delay 2 \
         -o /dev/null -w '%{{http_code}}' {url})\" != 000"
    )
}

/// The unit on, a restart, its answer on its port asked from the host, again
/// `retries` times, and only then the secrets that are no longer wanted.
pub(crate) fn start_steps(
    r: &Recipe,
    puts: &[Put],
    address: Ipv4Addr,
    port: u16,
    retries: u16,
) -> Built<[Step; 4]> {
    let answers = answers_sh(address, port, retries);
    Ok([
        in_root(
            r.enable_words,
            r.service,
            &systemd_argv("enable", &[], r.unit),
        )?,
        in_root(
            r.restart_words,
            r.service,
            &systemd_argv("restart", &[], r.unit),
        )?,
        Step::new(r.answer_words, "sh", strings(&["-c", &answers])),
        drop_old_secrets(r, puts)?,
    ])
}

/// The host of an origin, without its scheme and port.
pub(crate) fn host_of(origin: &str) -> &str {
    let rest = origin.split_once("://").map_or(origin, |(_, r)| r);
    rest.split(':').next().unwrap_or(rest)
}

/// The workshop's half of the names check: Obeya sends the workshop's site the landing site's host, so `[workshop] url` must be
/// `industry.<suffix>`, the name Caddy's door is written for. The service's
/// own half of the check stays in its file: the settings differ too much to
/// share it.
pub(crate) fn workshop_names(r: &Recipe, out: &mut Vec<String>, url: Option<&str>, suffix: &str) {
    let want = format!("{}.{suffix}", settings::INDUSTRY_NAME);
    match url {
        Some(url) if host_of(url) == want => {}
        Some(url) => out.push(format!(
            "industry.toml: [workshop] url {url:?} is not on {want}, the name Caddy gives \
             the workshop here: {}",
            r.workshop_calls_words
        )),
        None => out.push(format!(
            "industry.toml: [workshop] url is needed for {}",
            r.workshop_needed_words
        )),
    }
}

/// The secrets the service reads, and the key for its environment, checked.
/// Every problem names the variable, never its value. The App's key is not
/// one of them: Obeya acts as each person, through the workshop.
pub(crate) fn service_secrets(
    r: &Recipe,
    tokens: &str,
) -> Result<(Vec<(String, String)>, String), Stop> {
    let mut problems = Vec::new();
    let mut out = Vec::new();
    let missing = |name: &str| format!("{name} is not in industry's secrets");
    if r.millwrights_gateway {
        let gateway = settings::gateway_key_env(settings::MILLWRIGHT);
        match settings::envfile::value_of(tokens, &gateway) {
            None => problems.push(missing(&gateway)),
            Some(k) if k.len() < settings::GATEWAY_KEY_MIN || !word(&k) => {
                problems.push(format!(
                    "{gateway}: a gateway key is at least {} characters with no spaces",
                    settings::GATEWAY_KEY_MIN
                ));
            }
            Some(k) => out.push((gateway, k)),
        }
    }
    let key = match settings::envfile::value_of(tokens, r.key_env) {
        None => {
            problems.push(missing(r.key_env));
            String::new()
        }
        Some(k) if k.len() < KEY_MIN || !word(&k) => {
            problems.push(format!(
                "{}: {} is at least {KEY_MIN} characters with no spaces",
                r.key_env, r.key_words
            ));
            String::new()
        }
        Some(k) => k,
    };
    if problems.is_empty() {
        Ok((out, key))
    } else {
        Err(Stop::Settings(problems.join("\n")))
    }
}

/// The file the service's environment has its key from.
pub(crate) fn key_put(r: &Recipe, key: &str) -> Put {
    Put {
        path: r.key_file.to_owned(),
        owner: "root".to_owned(),
        mode: "0600",
        text: format!("{}={key}\n", r.key_env),
    }
}

/// The files the container gets, in the order they are written. `units` are
/// the service's, as its own table fills them: (name under
/// `/etc/systemd/system`, contents).
pub(crate) fn puts(
    r: &Recipe,
    config: String,
    secrets: Vec<(String, String)>,
    key: &str,
    units: Vec<(String, String)>,
) -> Vec<Put> {
    let mut out: Vec<Put> = secrets
        .into_iter()
        .map(|(name, value)| Put {
            path: format!("{}/{name}", r.secrets),
            owner: "root".to_owned(),
            mode: "0640",
            text: format!("{}\n", value.trim_end()),
        })
        .collect();
    out.push(key_put(r, key));
    out.push(Put {
        path: r.config.to_owned(),
        owner: "root".to_owned(),
        mode: "0640",
        text: config,
    });
    out.extend(units.into_iter().map(|(name, text)| Put {
        path: format!("/etc/systemd/system/{name}"),
        owner: "root".to_owned(),
        mode: "0644",
        text,
    }));
    out
}

/// The digest of everything [`steps`] writes: the files and the program.
pub(crate) fn digest(r: &Recipe, puts: &[Put], bin: &Path) -> Result<String, String> {
    let mut h = Sha256::new();
    let mut part = |name: &str, bytes: &[u8]| {
        h.update(name.as_bytes());
        h.update([0]);
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    for p in puts {
        part(
            &format!("{} {} {}", p.path, p.owner, p.mode),
            p.text.as_bytes(),
        );
    }
    let path = bin.join(r.program);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    part(r.program, &bytes);
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The digest of what the last run wrote, last of all.
pub(crate) fn applied(r: &Recipe) -> String {
    format!("{}.applied", r.state)
}

/// Whether the container of `on` answers that it has `address`.
pub(crate) fn found_at<R: Runner>(run: &R, on: Service, address: Ipv4Addr) -> bool {
    has_address(run, &Target::Service(on), address)
}

/// Whether the machine `on` answers that it has `address`.
pub(crate) fn has_address<R: Runner>(run: &R, on: &Target, address: Ipv4Addr) -> bool {
    let want = address.to_string();
    let Ok(ask) = root(&["hostname", "-I"]) else {
        return false;
    };
    run.machines()
        .exec(on, &ask)
        .ok()
        .filter(|ran| ran.ended.ok())
        .is_some_and(|ran| {
            let has = String::from_utf8_lossy(&ran.stdout);
            has.split_whitespace().any(|a| a == want)
        })
}

/// Refused unless the container is at `address`, filtered there: Caddy lets
/// that one into the workshop, and nothing else.
fn check_address<R: Runner>(r: &Recipe, run: &R, address: Ipv4Addr) -> Result<(), Stop> {
    let n = r.service.name();
    let filtered = run
        .machines()
        .nic(&Target::Service(r.service))
        .ok()
        .flatten()
        .is_some_and(|nic| nic.ipv4_filtered);
    if !filtered {
        return Err(Stop::Failed(format!(
            "{} has no address filter on its network device \
             (security.ipv4_filtering), so it could take another address than the \
             one Caddy lets into the workshop. Set it with incus config device set \
             {n} eth0 {FILTERED} and run this again",
            r.container_words
        )));
    }
    if found_at(run, r.service, address) {
        return Ok(());
    }
    let want = address.to_string();
    Err(Stop::Failed(format!(
        "{} is not at {want}, the address Caddy knows it by. \
         Nothing else on the bridge may hold it: then restart it with incus restart \
         {n} and run this again",
        r.container_words
    )))
}

fn turn_off(r: &Recipe) -> Built<Step> {
    in_root(
        r.turn_off_words,
        r.service,
        &systemd_argv("disable", &["--now"], r.unit),
    )
}

/// The service off for good: the unit off, and the digest gone with it, so
/// the run that turns it on again applies and starts it whatever the files
/// say.
pub(crate) fn off_steps(r: &Recipe) -> Built<Vec<Step>> {
    let ap = applied(r);
    Ok(vec![
        in_root(
            "forget what the last run applied",
            r.service,
            &["rm", "-f", &ap],
        )?,
        turn_off(r)?,
    ])
}

/// Whether the unit is on at boot and running now. A digest that matches is
/// not enough to skip the apply without both.
fn running<R: Runner>(r: &Recipe, run: &R) -> bool {
    ["is-enabled", "is-active"].iter().all(|q| {
        root(&systemd_argv(q, &["--quiet"], r.unit))
            .is_ok_and(|probe| machine::holds(run, r.service, &probe))
    })
}

/// Whether `/proc/<pid>/status` shows a process that can gain nothing:
/// `NoNewPrivs` set, and no capability held or to be had. A missing line is
/// a no.
pub(crate) fn sandbox_holds(status: &str) -> bool {
    bounded::missing_fence(status, &["CapEff", "CapBnd"]).is_none()
}

/// Refused unless the running service has the sandbox the unit asks for. One
/// that does not hold is stopped and kept off.
fn check_sandbox<R: Runner>(r: &Recipe, run: &R, say: &mut impl FnMut(&str)) -> Result<(), String> {
    let status = machine::asked(run, r.service, &root(&["sh", "-c", r.status_sh])?);
    if status.as_deref().is_some_and(sandbox_holds) {
        return Ok(());
    }
    run_steps(run, &[turn_off(r)?], say)?;
    Err(r.no_sandbox_words.to_owned())
}

/// The process systemd runs for the unit, 0 for none, and how often systemd
/// has started the unit anew by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Process {
    pub pid: u32,
    restarts: u32,
}

/// The unit's process now; None when the container does not say.
pub(crate) fn process<R: Runner>(r: &Recipe, run: &R) -> Option<Process> {
    let ask = systemd_argv("show", &["-p", "MainPID", "-p", "NRestarts"], r.unit);
    let shown = machine::asked(run, r.service, &root(&ask).ok()?)?;
    let of = |name: &str| {
        shown
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix('='))
            .and_then(|n| n.parse().ok())
    };
    Some(Process {
        pid: of("MainPID")?,
        restarts: of("NRestarts")?,
    })
}

/// What became of the process that a run started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fate {
    Runs,
    /// It ended, whether systemd has started another since or not.
    Ended,
    /// The container does not say.
    Unknown,
}

/// What became of `started`, the unit's process right after the restart. A
/// unit that systemd starts again and again is active for a moment each time,
/// so its state is not asked: only the same process still runs.
pub(crate) fn fate<R: Runner>(r: &Recipe, run: &R, started: Option<Process>) -> Fate {
    match (started, process(r, run)) {
        (_, None) => Fate::Unknown,
        (_, Some(now)) if now.pid == 0 => Fate::Ended,
        (None, Some(_)) => Fate::Unknown,
        (Some(started), Some(now)) if started == now => Fate::Runs,
        _ => Fate::Ended,
    }
}

/// The last words of a run whose service has no process to wait for: what
/// people see now, and what to do. `off` when the run turned its unit off.
fn ended_words(r: &Recipe, fate: Fate, off: bool) -> String {
    let guide = r.guide;
    let what = match fate {
        Fate::Unknown => {
            format!("{guide} did not answer, and its container does not say whether it still runs")
        }
        Fate::Ended | Fate::Runs => format!("{guide} ended before it answered"),
    };
    let off = if off {
        ", so it is turned off and does not start at boot"
    } else {
        ""
    };
    let log = ["journalctl", "-u", r.unit].join(" ");
    format!(
        "{what}{off}. People have no {guide} now. Look at its log with sudo incus exec {} -- {log}, \
         then run this again",
        r.service.name()
    )
}

/// A service that did not answer in the time a run waits, while the process
/// that the run started still ran under its sandbox.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Slow {
    started: Process,
    address: Ipv4Addr,
    port: u16,
}

impl Slow {
    /// Refused, with the run's last words, unless the process the run started
    /// still runs. It was seen under its sandbox, and a process that can gain
    /// nothing never leaves it, so the same process is under it still.
    pub fn still_runs<R: Runner>(&self, r: &Recipe, run: &R) -> Result<(), String> {
        match fate(r, run, Some(self.started)) {
            Fate::Runs => Ok(()),
            fate => Err(ended_words(r, fate, false)),
        }
    }

    /// The last words of the run: what people see now, and what to do. With
    /// `problems` of the rest of the run, those come first, and the run is
    /// needed again.
    pub fn words(&self, r: &Recipe, problems: &str) -> String {
        let guide = r.guide;
        let see = format!(
            "To see whether it answers, run curl -sS -m 5 -o /dev/null -w '%{{http_code}}\\n' \
             http://{}:{}/ on this host: any number but 000 is an answer",
            self.address, self.port
        );
        if problems.is_empty() {
            format!(
                "this command waits no longer for {guide}, which is still starting. People see \
                 no {guide} yet; it opens by itself as soon as it answers. Do not run this again \
                 meanwhile: that starts {guide} from the beginning. {see}"
            )
        } else {
            format!(
                "{problems}. And {guide} is still starting, so people see no {guide} yet. Do \
                 what is said above, but run this again only once {guide} answers. {see}"
            )
        }
    }
}

/// What [`bring_up`] tells its caller of the service's files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Files {
    /// They change from here on.
    Change,
    /// The service was started with them, whether it answers or not.
    Started,
}

/// The unit started with what was written, and its answer waited for. A
/// service that does not answer in that time is [`Slow`] while the process
/// this run started runs under its sandbox, and the run goes on with it; any
/// other fails the run.
fn start<R: Runner>(
    r: &Recipe,
    run: &R,
    puts: &[Put],
    (address, port): (Ipv4Addr, u16),
    retries: u16,
    tell: &impl Fn(Files) -> Result<(), String>,
    say: &mut impl FnMut(&str),
) -> Result<Option<Slow>, String> {
    let [enable, restart, answer, drop_secrets] = start_steps(r, puts, address, port, retries)?;
    let mut begun = run_steps(run, &[enable, restart], say).and_then(|()| tell(Files::Started));
    if begun.is_ok() {
        // Asked before the wait, so what ends in it is not taken for what
        // systemd starts after it.
        let started = process(r, run);
        match run_steps(run, &[answer], say) {
            Ok(()) => begun = run_steps(run, &[drop_secrets], say),
            Err(no_answer) => {
                say(&no_answer);
                let started = under_its_sandbox(r, run, started, say)?;
                run_steps(run, &[drop_secrets], say)?;
                return Ok(Some(Slow {
                    started,
                    address,
                    port,
                }));
            }
        }
    }
    let sandbox = check_sandbox(r, run, say);
    let failed: Vec<String> = [begun, sandbox]
        .into_iter()
        .filter_map(Result::err)
        .collect();
    if failed.is_empty() {
        Ok(None)
    } else {
        Err(failed.join("; "))
    }
}

/// `started`, when that process still runs and holds the sandbox; else why
/// the run ends. A unit that shows no process under its sandbox is turned
/// off, as [`check_sandbox`] does. The sandbox is read first: the same process
/// before and after that read is the one it was read of.
fn under_its_sandbox<R: Runner>(
    r: &Recipe,
    run: &R,
    started: Option<Process>,
    say: &mut impl FnMut(&str),
) -> Result<Process, String> {
    let status = machine::asked(run, r.service, &root(&["sh", "-c", r.status_sh])?);
    let holds = status.as_deref().is_some_and(sandbox_holds);
    let fate = fate(r, run, started);
    if let (true, Fate::Runs, Some(started)) = (holds, fate, started) {
        return Ok(started);
    }
    let off = match holds {
        true => Ok(()),
        false => run_steps(run, &[turn_off(r)?], say),
    };
    let words = if !holds && (status.is_some() || fate == Fate::Runs) {
        r.no_sandbox_words.to_owned()
    } else {
        ended_words(r, fate, !holds && off.is_ok())
    };
    Err(match off {
        Ok(()) => words,
        Err(e) => format!("{e}; {words}"),
    })
}

/// The service's container up to date: its files, its program, its unit
/// started under its sandbox, and Caddy's names. A service that is [`Slow`] to
/// answer gets its names too, and is not recorded as applied, so the next run
/// starts it anew. `tell` hears of the files before the first of them changes and
/// as soon as the service was started with them; where it fails, so does the run.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bring_up<R: Runner>(
    r: &Recipe,
    run: &R,
    l: &Layout,
    held: &crate::workshop::Alone,
    loaded: &Loaded,
    image: &str,
    address: Ipv4Addr,
    port: u16,
    retries: u16,
    files: Vec<Put>,
    bin: &Path,
    tell: &impl Fn(Files) -> Result<(), String>,
    say: &mut impl FnMut(&str),
) -> Result<Option<Slow>, Stop> {
    let digest = digest(r, &files, bin).map_err(Stop::Failed)?;
    let made = container_steps(r, image, address).map_err(Stop::Failed)?;
    run_steps(run, &made, say).map_err(Stop::Failed)?;
    check_address(r, run, address)?;
    let was = machine::read(run, r.service, &applied(r)).ok().flatten();
    if was.as_deref() == Some(digest.as_str()) && running(r, run) {
        say(r.applied_words);
        tell(Files::Started).map_err(Stop::Failed)?;
    } else {
        let put = steps(r, bin, &files).map_err(Stop::Failed)?;
        tell(Files::Change).map_err(Stop::Failed)?;
        run_steps(run, &put, say).map_err(Stop::Failed)?;
        let at = (address, port);
        let slow = start(r, run, &files, at, retries, tell, say).map_err(Stop::Failed)?;
        if let Some(slow) = slow {
            slow.still_runs(r, run).map_err(Stop::Failed)?;
            return match crate::workshop::names_again(run, l, held, loaded, say) {
                Ok(()) => Ok(Some(slow)),
                Err(Stop::Failed(e)) => Err(Stop::Failed(slow.words(r, &e))),
                Err(settings) => Err(settings),
            };
        }
        let done = Put {
            path: applied(r),
            owner: "root".to_owned(),
            mode: "0600",
            text: format!("{digest}\n"),
        };
        let done = machine::put_in(r.service, &done).map_err(Stop::Failed)?;
        run_steps(run, &[done], say).map_err(Stop::Failed)?;
    }
    crate::workshop::names_again(run, l, held, loaded, say).map(|()| None)
}

/// Where root in the workshop's container asks the workshop with an annex's
/// key: the port, and curl's words for where it asks from. The workshop
/// answers annexes at the people's port `people` while it has that, and else
/// at their own alone, where it knows root by a port of root's.
pub fn asks_at(by: ServedBy, people: u16) -> (u16, &'static [&'static str]) {
    match by {
        ServedBy::Workshop => (people, &[]),
        ServedBy::Program => (ANNEXES_PORT, &["--local-port", "600-1023"]),
    }
}

/// The factories the running workshop serves this service for, asked in its
/// container as the landing site ([`asks_at`]), with the service's key on
/// curl's standard input. The workshop reads them when it starts, so a
/// factory turned on since is not among them until it restarts.
pub(crate) fn ask_served<R: Runner>(
    r: &Recipe,
    run: &R,
    landing: &str,
    port: u16,
    key: &str,
) -> Result<std::collections::BTreeSet<String>, String> {
    let authority = landing.split_once("://").map_or(landing, |(_, a)| a);
    let (port, from) = asks_at(SERVED_BY, port);
    let url = format!("http://127.0.0.1:{port}{}", r.served_route);
    let mut headers = format!("Host: {authority}\n{}: {key}\n", r.header);
    if let Some(name) = r.names_itself {
        headers.push_str(&format!(
            "{}: {name}\n",
            settings::view::annex::ANNEX_HEADER
        ));
    }
    let curl = [
        "curl",
        "-q",
        "-sS",
        "--max-time",
        "30",
        "-H",
        "@-",
        "-w",
        "\n%{http_code}",
    ];
    let ask = Run {
        stdin: Some(Secret::new(headers)),
        ..root(&[&curl[..], from, &[&url]].concat())?
    };
    let failed = |why: String| format!("curl in the workshop's container: {why}");
    let out = run
        .machines()
        .exec(&Target::Service(Service::Workshop), &ask)
        .map_err(|f| failed(f.to_string()))?;
    if !out.ended.ok() {
        return Err(failed(out.failure()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", &text));
    if status.trim() != "200" {
        return Err(format!(
            "the workshop answered {}",
            bounded::word(status.trim())
        ));
    }
    let v: Value = serde_json::from_str(body).map_err(|_| "the workshop's answer does not read")?;
    v["factories"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| f.as_str().map(str::to_owned))
                .collect()
        })
        .ok_or_else(|| "the workshop's answer names no factories".to_owned())
}

/// The unit files' fill, the same four placeholders in both services'
/// units: the paths are the recipe's.
pub(crate) fn fill(r: &Recipe, text: &str) -> String {
    text.replace("@STATE@", r.state)
        .replace("@CONFIG@", r.config)
        .replace("@SECRETS@", r.secrets)
        .replace("@KEY_FILE@", r.key_file)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the Interface's program has the people's address, root asks with
    /// an annex's key at the annexes' port alone, from a port of root's.
    #[test]
    fn root_asks_with_an_annexs_key_where_annexes_are_answered() {
        assert_eq!(asks_at(ServedBy::Workshop, 8490), (8490, &[][..]));
        let (port, from) = asks_at(ServedBy::Program, 8490);
        assert_eq!((port, from), (811, &["--local-port", "600-1023"][..]));
    }
}
