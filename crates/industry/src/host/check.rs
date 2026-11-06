//! The health check `init`, `doctor` and `upgrade` end with: the units run,
//! a container on the bridge reaches GitHub and the gateway, and the loop
//! has written what it decided.

use settings::Settings;

use super::layout::Layout;
use super::units::ENABLE;
use crate::create::{self, Runner};

/// The throwaway container the check makes and removes.
pub const PROBE: &str = "industry-check";
const IMAGE: &str = "images:alpine/3.22";

fn v(a: &[&str]) -> Vec<String> {
    a.iter().map(|x| (*x).to_owned()).collect()
}

fn ok<R: Runner>(r: &R, program: &str, args: &[String]) -> bool {
    r.ask(program, args).is_ok_and(|o| o.ok())
}

/// The units a host with these settings runs.
pub fn running(s: &Settings) -> Vec<&'static str> {
    let mut u = ENABLE.to_vec();
    if s.millwright.is_some() {
        u.push("industry-millwright.timer");
    }
    u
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

/// Every failure, each on a line; none when the host is well.
pub fn run<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    say: &mut impl FnMut(&str),
) -> Result<(), Vec<String>> {
    let mut failed = Vec::new();
    for u in running(s) {
        if !ok(r, "systemctl", &v(&["is-active", "--quiet", u])) {
            failed.push(format!("{u} is not running (journalctl -u {u})"));
        }
    }
    if !ok(r, "incus", &v(&["info", PROBE])) {
        let launched = r.run(
            "incus",
            &v(&["launch", IMAGE, PROBE, "--ephemeral", "--quiet"]),
        );
        if !launched.is_ok_and(|o| o.ok()) {
            failed.push(format!(
                "cannot start a container from {IMAGE} on the bridge"
            ));
        }
    }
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
    let _ = r.ask("incus", &v(&["delete", "--force", PROBE]));
    let status = format!(
        "for i in $(seq 30); do {} status --state {} >/dev/null 2>&1 && exit 0; sleep 2; done; exit 1",
        l.bin().join("industry").display(),
        l.state("loop").display()
    );
    if !ok(r, "sh", &v(&["-c", &status])) {
        failed.push("the loop has written no status (industry status)".to_owned());
    }
    let names = super::answers::load(l).ok().flatten().and_then(|a| a.names);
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
