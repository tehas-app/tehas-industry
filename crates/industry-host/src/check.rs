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
use provision::layout::units::{ENABLE, units};

/// The throwaway container the check makes and removes.
pub const PROBE: &str = "industry-check";
const IMAGE: &str = "images:alpine/3.22";

fn v(a: &[&str]) -> Vec<String> {
    a.iter().map(|x| (*x).to_owned()).collect()
}

fn ok<R: Runner>(r: &R, program: &str, args: &[String]) -> bool {
    r.ask(program, args).is_ok_and(|o| o.ok())
}

/// The probe container, there already or launched now. A launch that fails
/// gives its own reason: a broken Incus is not a broken network.
fn probe<R: Runner>(r: &R) -> Result<(), String> {
    if ok(r, "incus", &v(&["info", PROBE])) {
        return Ok(());
    }
    let start = format!("cannot start a container from {IMAGE} on the bridge");
    match r.run_last_error(
        "incus",
        &v(&["launch", IMAGE, PROBE, "--ephemeral", "--quiet"]),
        &[],
    ) {
        Ok(o) if o.ok() => Ok(()),
        Ok(o) => Err(format!("{start}: {}", o.failure())),
        Err(e) => Err(format!("{start}: {e}")),
    }
}

/// From the probe container: GitHub, and the gateway when there is one.
fn reach<R: Runner>(r: &R, s: &Settings, failed: &mut Vec<String>) {
    let github = "for i in $(seq 30); do wget -q -T 5 --spider https://github.com && exit 0; sleep 2; done; exit 1";
    if !ok(r, "incus", &v(&["exec", PROBE, "--", "sh", "-c", github])) {
        failed.push("a container on the bridge cannot reach https://github.com".to_owned());
    }
    if let Some(g) = &s.gateway {
        let (ip, port) = (g.listen.ip().to_string(), g.listen.port().to_string());
        if !ok(
            r,
            "incus",
            &v(&["exec", PROBE, "--", "nc", "-z", "-w", "3", &ip, &port]),
        ) {
            failed.push(format!(
                "a container on the bridge cannot reach the gateway at {}",
                g.listen
            ));
        }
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
    let result = r.ask(
        "systemctl",
        &v(&["show", "--property=Result", "--value", MILLWRIGHT]),
    );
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
    for name in have.iter().filter(|n| n.starts_with(&prefix)) {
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

/// Each factory machine whose limits or tehas.slice differ from its size,
/// a line for each: what `doctor` adds to the check. A machine not made yet
/// has nothing to differ, and a stopped one has no slice to read; both are
/// said, not failed.
pub fn sizes<R: Runner>(r: &R, s: &Settings, say: &mut impl FnMut(&str)) -> Vec<String> {
    let settings::Backend::Incus { user, image, .. } = &s.backend;
    let mut failed = Vec::new();
    for (name, f) in &s.factories {
        let Some(size) = s.sizes.get(&f.size) else {
            failed.push(format!("{name}: no size {} in the settings", f.size));
            continue;
        };
        let m = create::Machine {
            name,
            user,
            image,
            cpus: size.cpus,
            memory_gib: size.memory_gib,
        };
        if !ok(r, "incus", &v(&["info", name])) {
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
        if !ok(r, "incus", &v(&["exec", name, "--", "true"])) {
            say(&format!(
                "{name}: the machine is stopped; its slice is not checked"
            ));
            continue;
        }
        if let Err(e) = create::check_slice(r, &m) {
            failed.push(format!("{name}: {e}: {fix}"));
        }
    }
    failed
}

/// Every failure, each on a line; none when the host is well. The check
/// `init` and `upgrade` end with: millwright's last run is said.
pub fn run<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    say: &mut impl FnMut(&str),
) -> Result<(), Vec<String>> {
    check(r, l, s, LastRun::Said, say)
}

/// The check `doctor` runs: as `run`, and millwright's last run fails it.
/// It also names each extra milestone ([`extra_milestones`]).
pub fn doctor<R: Runner>(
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
        let Ok(out) = r.ask(
            "incus",
            &v(&[
                "exec",
                service_containers::workshop::CONTAINER,
                "--",
                "cat",
                &file,
            ]),
        ) else {
            continue;
        };
        if !out.ok() {
            continue;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        for title in text.lines().map(str::trim).filter(|t| !t.is_empty()) {
            say(&format!(
                "{name}: milestone {title:?} sits between next and the backlog, so it is no slot and industry leaves it alone; move its tickets and close it on GitHub, or drop it in the Milestones view once it is empty"
            ));
        }
    }
}

fn check<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    last: LastRun,
    say: &mut impl FnMut(&str),
) -> Result<(), Vec<String>> {
    let mut failed = Vec::new();
    for u in running(s) {
        if !ok(r, "systemctl", &v(&["is-active", "--quiet", u])) {
            failed.push(format!("{u} is not running (journalctl -u {u})"));
        }
    }
    millwright(r, l, s, last, &mut failed, say);
    match probe(r) {
        Ok(()) => reach(r, s, &mut failed),
        Err(e) => failed.push(e),
    }
    let _ = r.ask("incus", &v(&["delete", "--force", PROBE]));
    let status = format!(
        "for i in $(seq 30); do {} status --state {} >/dev/null 2>&1 && exit 0; sleep 2; done; exit 1",
        l.bin().join("industry").display(),
        l.state("loop").display()
    );
    if !ok(r, "sh", &v(&["-c", &status])) {
        failed.push("the loop has written no status (industry status)".to_owned());
    }
    let names = provision::layout::answers::load(l)
        .ok()
        .flatten()
        .and_then(|a| a.names);
    if names.is_some() && !ok(r, "systemctl", &v(&["is-active", "--quiet", "caddy"])) {
        failed.push("caddy, the front of the factories' names, is not running".to_owned());
    }
    developers(r, l, s, names.is_some(), say);
    if failed.is_empty() {
        say("the check passed");
        Ok(())
    } else {
        Err(failed)
    }
}
