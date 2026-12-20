//! The health check `init`, `doctor` and `upgrade` end with: the units run,
//! millwright's unit loads the layers the settings name, a container on the
//! bridge reaches GitHub and the gateway, and the loop has written what it
//! decided. Millwright's last run fails only `doctor`: `init` and `upgrade`
//! say it, since that run came before them and a failed upgrade check puts
//! the old release back.

use std::collections::BTreeSet;
use std::path::Path;

use settings::Settings;

use provision::create::{self, Runner};
use provision::layout::Layout;
use provision::layout::{ENABLE, units};
use provision::{
    BridgeProbe, GuestPath, MachineName, MachineState, Machines, Reach, Service, Status, Target,
};

use super::HostRunner;
use super::front;

fn v(a: &[&str]) -> Vec<String> {
    a.iter().map(|x| (*x).to_owned()).collect()
}

fn ok<R: Runner>(r: &R, program: &str, args: &[String]) -> bool {
    r.ask(program, args).is_ok_and(|o| o.ok())
}

/// From a throwaway container on the bridge: GitHub, and the gateway when
/// there is one. A container that cannot be started gives its own reason:
/// a broken host is not a broken network.
fn reach(probe: &impl BridgeProbe, s: &Settings, failed: &mut Vec<String>) {
    let mut targets = vec![Reach::GitHub];
    if let Some(g) = &s.gateway {
        targets.push(Reach::Gateway(g.listen));
    }
    match probe.reach(&targets) {
        Ok(reached) => failed.extend(reached.into_iter().filter(|(_, ok)| !ok).map(
            |(t, _)| match t {
                Reach::GitHub => {
                    "a container on the bridge cannot reach https://github.com".to_owned()
                }
                Reach::Gateway(at) => {
                    format!("a container on the bridge cannot reach the gateway at {at}")
                }
            },
        )),
        Err(e) => failed.push(e.to_string()),
    }
}

/// One read says the machine is gone and the strict read says it is there:
/// nothing is guessed from a pair that disagrees.
const GONE_AND_THERE: &str = "its state says it is not there and the host's list says it is";

/// A factory's machine as init and the doctor read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// The port's strict read answered, and the machine is not there.
    Missing,
    Running,
    Stopped,
    /// There, in a status that is neither running nor stopped: its word.
    Other(String),
}

/// What the host says of factory `name`'s machine. A name no machine can
/// have, or a read that cannot answer, is an error: whether a machine is
/// there is the port's strict read's answer, so a broken read never passes
/// as a machine not made.
pub fn found<R: Runner>(r: &R, name: &str) -> Result<Found, String> {
    let m = MachineName::new(name).map_err(|e| e.to_string())?;
    let t = Target::Factory(m);
    match r.machines().exists(&t) {
        Ok(false) => Ok(Found::Missing),
        Err(f) => Err(f.to_string()),
        // The machine is there; only its word is still unknown. A state
        // that still says it is not, or that does not read, is an error:
        // the two reads disagree, and nothing is guessed from that.
        Ok(true) => match r.machines().status(&t) {
            Ok(Status::Running) => Ok(Found::Running),
            Ok(Status::Stopped) => Ok(Found::Stopped),
            Ok(Status::Other(word)) => Ok(Found::Other(word)),
            Ok(Status::Missing) => Err(GONE_AND_THERE.to_owned()),
            Err(f) => Err(f.to_string()),
        },
    }
}

/// The units a host with these settings runs.
pub fn running(s: &Settings) -> Vec<&'static str> {
    let mut u = ENABLE.to_vec();
    if s.millwright.is_some() {
        u.push("industry-millwright.timer");
    }
    u
}

const MILLWRIGHT: &str = "industry-millwright.service";

fn credentials(unit: &str) -> BTreeSet<&str> {
    unit.lines()
        .filter(|l| l.starts_with("LoadCredentialEncrypted="))
        .collect()
}

/// What the check does with millwright's last run, which systemd keeps
/// until the timer starts the service again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LastRun {
    /// `doctor`: a failed run fails the check.
    Fails,
    /// `init` and `upgrade`: a failed run is said. It came before the
    /// change they made, so it says nothing of the change.
    Said,
}

/// Millwright's unit against the settings: the credential lines it has and
/// the ones the settings give it, and its last run. Its timer stays active
/// while every run fails, so the timer alone says nothing of the runs.
fn millwright<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    last: LastRun,
    failed: &mut Vec<String>,
    say: &mut impl FnMut(&str),
) {
    let Some(m) = &s.millwright else {
        return;
    };
    let factories: Vec<String> = m.factories.keys().cloned().collect();
    let wanted = units(l, Path::new(""), Some(&factories))
        .into_iter()
        .find(|(n, _)| n == MILLWRIGHT)
        .map(|(_, text)| text)
        .unwrap_or_default();
    let path = l.units().join(MILLWRIGHT);
    match std::fs::read_to_string(&path) {
        Ok(have) => {
            let (want, have) = (credentials(&wanted), credentials(&have));
            for line in want.difference(&have) {
                failed.push(format!(
                    "{MILLWRIGHT} lacks {line}, which the settings' [millwright] factories need (sudo industry init --units-only)"
                ));
            }
            for line in have.difference(&want) {
                failed.push(format!(
                    "{MILLWRIGHT} has {line}, which the settings' [millwright] factories no longer name (sudo industry init --units-only)"
                ));
            }
        }
        Err(e) => failed.push(format!(
            "{}: {e} (sudo industry init --units-only)",
            path.display()
        )),
    }
    let show = argv_owners::systemd_argv("show", &["--property=Result", "--value"], MILLWRIGHT);
    let result = r.ask(show[0], &v(&show[1..]));
    let problem = match result {
        Ok(o) if o.ok() => {
            let said = String::from_utf8_lossy(&o.stdout).trim().to_owned();
            (said != "success").then(|| {
                format!(
                    "{MILLWRIGHT}'s last run failed: {} (journalctl -u {MILLWRIGHT})",
                    if said.is_empty() { "no result" } else { &said }
                )
            })
        }
        _ => Some(format!(
            "cannot read the last result of {MILLWRIGHT} (systemctl show {MILLWRIGHT})"
        )),
    };
    match (problem, last) {
        (Some(p), LastRun::Fails) => failed.push(p),
        (Some(p), LastRun::Said) => say(&p),
        (None, _) => {}
    }
}

/// What a person needs to reach the gateway, said and not failed: the
/// factories run without it. A person with no key yet, a key no person
/// names any more, and a host whose gateway has no name on the tailnet.
fn developers<R: Runner>(r: &R, l: &Layout, s: &Settings, named: bool, say: &mut impl FnMut(&str)) {
    if !s.developers.is_empty() && !named {
        say(
            "the settings name developers, but with no answer `names` the gateway has no name on the tailnet for them",
        );
    }
    let Ok(text) = super::creds::read(r, l, &super::creds::layer(None)) else {
        return;
    };
    let have = super::creds::names(&text);
    for d in s.developers.keys() {
        let key = settings::developer_key_env(d);
        if !have.contains(&key) {
            say(&format!(
                "developer {d} has no key yet: sudo industry developer key {d}"
            ));
        }
    }
    let prefix = format!("{}DEV_", settings::GATEWAY_KEY_PREFIX);
    let shown = super::creds::shown_names(&text);
    for name in shown.iter().filter(|n| n.starts_with(&prefix)) {
        // A factory called dev-something has a key of this shape too.
        let used = s
            .developers
            .keys()
            .map(|d| settings::developer_key_env(d))
            .chain(s.factories.keys().map(|f| settings::gateway_key_env(f)))
            .any(|k| &k == name);
        if !used {
            say(&format!(
                "{name} is a key no developer of the settings uses; it can go"
            ));
        }
    }
}

/// The adapter hosts, as the check opens them: every row of the host that
/// the rows file names answers on its socket, every row of the workshop's
/// container has its pin there, and a factory of the 2.2 line on the gateway
/// holds no App key on its machine. Off the gateway a create and an upgrade
/// give it that key themselves, so nothing is said of it: a failed check
/// rolls `industry upgrade` back. The credential host is gone and is knocked
/// no more, nor said.
/// No rows file says nothing: `init` has not stood the hosts up yet.
fn adapter_hosts<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    failed: &mut Vec<String>,
    say: &mut impl FnMut(&str),
) {
    let rows = match super::adapter::read_rows(l) {
        Ok(Some(d)) => d,
        Ok(None) => return,
        Err(e) => {
            failed.push(e);
            return;
        }
    };
    // A row that does not answer is said, not failed: the check names it
    // and a person decides, as with millwright's last run in `init`.
    let host = settings::view::Place::Host.word();
    let mut knock = |id: &str, who: &str| {
        let at = super::adapter::sock_dir(l, id).join("console.sock");
        if !super::adapter::answers(&at) {
            say(&format!(
                "the adapter host of {who} does not answer on {} (journalctl -u {})",
                at.display(),
                super::adapter::adapter_unit_name(id)
            ));
        }
    };
    // The workshop's rows have their sockets in its container.
    for row in rows.rows.iter().filter(|row| row.place == host) {
        knock(&row.id, &row.repository);
    }
    workshop_pins(r, l, s, &rows, say);
    let settings::Backend::Incus { user, .. } = &s.backend;
    for (name, f) in &s.factories {
        // The question a create and an upgrade ask before they give the key.
        let pair = create::upstream_push(s, f, &r.kit_words(), &f.tag);
        if !create::crosses_2_2(&f.tag) || matches!(pair, Ok(None)) {
            continue;
        }
        match found(r, name) {
            Ok(Found::Running) => {}
            Ok(Found::Missing) => continue,
            Ok(Found::Stopped | Found::Other(_)) => {
                say(&format!(
                    "{name}: the machine is not running; whether it still holds the App's key is not checked"
                ));
                continue;
            }
            Err(e) => {
                failed.push(format!("{name}: {e}"));
                continue;
            }
        }
        let path = create::app_key_on_machine(user);
        match keeps_key(r, name, user, &path) {
            Ok(true) => failed.push(format!(
                "{name}: its machine still holds the App's key at {path}, which it no longer uses: it reaches GitHub through the gateway (drain it, then sudo industry factory create {name}, which takes the key away, then undrain it)"
            )),
            Ok(false) => {}
            Err(e) => failed.push(format!("{name}: the App's key on its machine cannot be read: {e}")),
        }
    }
}

/// Says each repository the workshop's container has a row for while the
/// rows file has no pin of it: the gateway takes a client by its pin alone,
/// so nothing that row sends gets through.
fn workshop_pins<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    rows: &super::adapter::RowsDoc,
    say: &mut impl FnMut(&str),
) {
    // With no answers on the host the settings repository has no name here,
    // and then no row of it is asked for either.
    let settings_repo = provision::layout::load(l)
        .ok()
        .flatten()
        .and_then(|a| super::adapter::settings_repo(&a.settings_url).ok())
        .unwrap_or_default();
    let mut unknown = provision::workshop_rows(s, &settings_repo).unwrap_or_default();
    unknown.retain(|want| {
        !rows
            .rows
            .iter()
            .any(|row| row.id == want.id.as_str() && !row.spki.is_empty())
    });
    if unknown.is_empty() || !matches!(service_containers::workshop::has_container(r), Ok(true)) {
        return;
    }
    for row in unknown {
        say(&format!(
            "the gateway does not know the workshop's certificate for {}: sudo industry workshop create",
            row.repository
        ));
    }
}

/// Whether factory `name`'s machine runs on the gateway and holds the App's
/// key at `path` all the same. Settings that name a pair only ask for the
/// gateway, and no upgrade moves a running factory there: the machine is on
/// it once an install has put the client certificate in root's folder.
fn keeps_key<R: Runner>(r: &R, name: &str, user: &str, path: &str) -> Result<bool, String> {
    let machine = Target::Factory(MachineName::new(name).map_err(|e| e.to_string())?);
    let holds = |path: &str| {
        let guest = GuestPath::new(path).map_err(|e| e.to_string())?;
        let read = r.machines().read(&machine, &guest);
        read.map(|b| b.is_some()).map_err(|e| e.to_string())
    };
    Ok(holds(&create::client_cert_on_machine(user))? && holds(path)?)
}

/// Each factory machine whose limits or tehas.slice differ from its size,
/// a line for each: what `doctor` adds to the check. A machine not made yet
/// has nothing to differ, and a stopped one has no slice to read; both are
/// said, not failed.
pub fn sizes<R: Runner>(r: &R, s: &Settings, say: &mut impl FnMut(&str)) -> Vec<String> {
    let settings::Backend::Incus { user, image, .. } = &s.backend;
    let mut failed = Vec::new();
    for (name, f) in &s.factories {
        let size = &f.limits;
        let m = create::Machine {
            name,
            user,
            image,
            cpus: size.cpus,
            memory_gib: size.memory_gib,
        };
        let found = match found(r, name) {
            Ok(found) => found,
            Err(e) => {
                failed.push(format!("{name}: {e}"));
                continue;
            }
        };
        if found == Found::Missing {
            say(&format!("{name}: no machine yet; its size is not checked"));
            continue;
        }
        let fix = format!("sudo industry factory create {name}");
        match create::limits_off(r, &m) {
            Ok(off) => failed.extend(
                off.iter()
                    .map(|o| format!("{name}: {o} (size {}): {fix}", f.size)),
            ),
            Err(e) => failed.push(format!("{name}: {e}")),
        }
        let not_running = match &found {
            Found::Stopped => Some("is stopped".to_owned()),
            Found::Other(word) => Some(format!("is not running ({word})")),
            Found::Missing | Found::Running => None,
        };
        if let Some(how) = not_running {
            say(&format!(
                "{name}: the machine {how}; its slice is not checked"
            ));
            continue;
        }
        if let Err(e) = create::check_slice(r, &m) {
            failed.push(format!("{name}: {e}: {fix}"));
        }
        match create::cycles_behind(r, &m, size.concurrency) {
            Ok(Some(line)) => failed.push(format!("{name}: {line}")),
            Ok(None) => {}
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    failed
}

/// What the host keeps for itself beside its factories: CPUs and GiB.
const HOST_CPUS: u32 = 2;
const HOST_MEMORY_GIB: u32 = 8;

/// Whether the factories' sizes fit a host of `cpus` CPUs and `memory_gib`
/// GiB less what it keeps for itself: a line for the cycles and one for the
/// memory that do not, each a note, since a size is a ceiling, not a
/// reservation, and the pool's ceiling bounds what runs together.
pub fn fits(s: &Settings, cpus: u32, memory_gib: u32) -> Vec<String> {
    let cycles: u32 = s.factories.values().map(|f| f.limits.concurrency).sum();
    let memory: u32 = s.factories.values().map(|f| f.limits.memory_gib).sum();
    let (cpus_left, memory_left) = (
        cpus.saturating_sub(HOST_CPUS),
        memory_gib.saturating_sub(HOST_MEMORY_GIB),
    );
    let mut notes = Vec::new();
    if cycles > cpus_left {
        notes.push(format!(
            "the factories run up to {cycles} cycles at once and the host has {cpus_left} CPUs for them ({cpus} less {HOST_CPUS}): the pool's ceiling bounds what runs together"
        ));
    }
    if memory > memory_left {
        notes.push(format!(
            "the factories' machines may use {memory} GiB together and the host has {memory_left} GiB for them ({memory_gib} less {HOST_MEMORY_GIB}): with every factory full, builds can run out of memory"
        ));
    }
    notes
}

/// Every failure, each on a line; none when the host is well. The check
/// `init` and `upgrade` end with: millwright's last run is said.
pub fn run<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    say: &mut impl FnMut(&str),
) -> Result<(), Vec<String>> {
    check(r, l, s, LastRun::Said, say)
}

/// The check `doctor` runs: as `run`, and millwright's last run fails it.
/// It also names each extra milestone ([`extra_milestones`]).
pub fn doctor<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    say: &mut impl FnMut(&str),
) -> Result<(), Vec<String>> {
    extra_milestones(r, s, say);
    check(r, l, s, LastRun::Fails, say)
}

/// Says each open industry milestone between a factory's next and its
/// backlog, as the workshop's milestones pass last found them: no slot,
/// which industry leaves alone (spec `docs/specs/2026-11-12-release-target.md`,
/// "Three milestones"). A note, not a failure: nothing is wrong with the
/// host, and a person decides what goes. A file that cannot be read says
/// nothing; the workshop's own check covers the container.
pub fn extra_milestones<R: Runner>(r: &R, s: &Settings, say: &mut impl FnMut(&str)) {
    for name in s.factories.keys() {
        if s.tickets(name) != settings::Tickets::Managed
            || s.milestones(name) != settings::Milestones::Industry
        {
            continue;
        }
        let file = format!(
            "{}/{name}.extra",
            service_containers::workshop::MILESTONES_EXTRA
        );
        let Ok(file) = GuestPath::new(&file) else {
            continue;
        };
        let workshop = Target::Service(Service::Workshop);
        let Ok(Some(bytes)) = r.machines().read(&workshop, &file) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for title in text.lines().map(str::trim).filter(|t| !t.is_empty()) {
            say(&format!(
                "{name}: milestone {title:?} sits between next and the backlog, so it is no slot and industry leaves it alone; move its tickets and close it on GitHub, or drop it in the Milestones view once it is empty"
            ));
        }
    }
}

fn check<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    last: LastRun,
    say: &mut impl FnMut(&str),
) -> Result<(), Vec<String>> {
    let mut failed = Vec::new();
    for u in running(s) {
        let active = argv_owners::systemd_argv("is-active", &["--quiet"], u);
        if !ok(r, active[0], &v(&active[1..])) {
            failed.push(format!("{u} is not running (journalctl -u {u})"));
        }
    }
    millwright(r, l, s, last, &mut failed, say);
    reach(&r.host(), s, &mut failed);
    let status = format!(
        "for i in $(seq 30); do {} status --state {} >/dev/null 2>&1 && exit 0; sleep 2; done; exit 1",
        l.bin().join("industry").display(),
        l.state("loop").display()
    );
    if !ok(r, "sh", &v(&["-c", &status])) {
        failed.push("the loop has written no status (industry status)".to_owned());
    }
    let names = provision::layout::load(l)
        .ok()
        .flatten()
        .and_then(|a| a.names);
    let caddy = argv_owners::systemd_argv("is-active", &["--quiet"], "caddy");
    if names.is_some() && !ok(r, caddy[0], &v(&caddy[1..])) {
        failed.push("caddy, the front of the factories' names, is not running".to_owned());
    }
    match front::pinned() {
        Ok(pin) => {
            if let Some(m) = front::refused(l, &pin, std::env::consts::ARCH) {
                say(&m);
            }
        }
        Err(e) => say(&e),
    }
    developers(r, l, s, names.is_some(), say);
    adapter_hosts(r, l, s, &mut failed, say);
    if failed.is_empty() {
        say("the check passed");
        Ok(())
    } else {
        Err(failed)
    }
}
