//! `drain`, `undrain`, `start`, `stop` and `destroy` on the `incus` backend
//! (spec, "Backends"). A drain is tehas's own, `tehas drain`, and never
//! stops a cycle (AGENTS.md rule 3). The machine is stopped or destroyed
//! only once its factory is drained and no cycle runs.

use factory_api::{Drain, LimitShow, Status};

use crate::backend::{Backend, Output};
use crate::create::Runner;

/// How long one `tehas drain --wait` waits, under the backend's timeout.
pub const DRAIN_WAIT: u32 = 15;

/// The reason `tehas drain` gives its limit.
const DRAINING: &str = "draining";

/// The state of a factory's machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Machine {
    Missing,
    Running,
    Stopped,
}

/// Ask Incus for the state of `name`'s machine.
pub fn machine<R: Runner>(runner: &R, name: &str) -> Result<Machine, String> {
    let out = runner
        .ask(
            "incus",
            &["query".to_owned(), format!("/1.0/instances/{name}/state")],
        )
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        // Any other failure is not taken to mean the machine is gone.
        if out.stderr.contains("not found") {
            return Ok(Machine::Missing);
        }
        return Err(format!("the machine's state: {}", out.failure()));
    }
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("the machine's state: {e}"))?;
    match v["status"].as_str() {
        Some("Running") => Ok(Machine::Running),
        Some("Stopped") => Ok(Machine::Stopped),
        other => Err(format!(
            "the machine's state: {other:?} is neither running nor stopped"
        )),
    }
}

async fn tehas<B: Backend>(backend: &B, name: &str, args: &[&str]) -> Result<Output, String> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    backend
        .run(name, &args)
        .await
        .map_err(|e| format!("tehas {}: {e}", args[0]))
}

fn issues(running: &[u64]) -> String {
    running
        .iter()
        .map(|i| format!("#{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Drain the factory and wait until no cycle runs. The drain lasts until
/// `undrain`, so stopping this command leaves it in place.
pub async fn drain<B: Backend>(
    backend: &B,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let wait = DRAIN_WAIT.to_string();
    let mut last: Option<Vec<u64>> = None;
    loop {
        let out = tehas(backend, name, &["drain", "--wait", &wait, "--json"]).await?;
        // 1 is "cycles still run", with the same answer.
        if !matches!(out.status, Some(0 | 1)) {
            return Err(format!("tehas drain: {}", out.failure()));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let d = Drain::parse(&text).map_err(|e| format!("tehas drain: {e}"))?;
        if d.drained {
            say("drained: no cycle runs, and none starts until undrain");
            return Ok(());
        }
        if last.as_ref() != Some(&d.running) {
            say(&format!(
                "draining; waiting for {} to finish",
                issues(&d.running)
            ));
            last = Some(d.running);
        }
    }
}

/// Clear a drain, so the loop sets the factory's limits again. A limit
/// set until cleared for another reason is a person's, and is left alone.
pub async fn undrain<B: Backend>(
    backend: &B,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let out = tehas(backend, name, &["limit", "--json"]).await?;
    if !out.ok() {
        return Err(format!("tehas limit: {}", out.failure()));
    }
    let shown = LimitShow::parse(&String::from_utf8_lossy(&out.stdout))
        .map_err(|e| format!("tehas limit: {e}"))?;
    if !shown.limit.lasts() {
        say("not drained");
        return Ok(());
    }
    if shown.limit.reason.as_deref() != Some(DRAINING) {
        return Err(format!(
            "its limit lasts until cleared but is not a drain ({:?}); a person set it, so clear it on the factory",
            shown.limit.reason.as_deref().unwrap_or("no reason")
        ));
    }
    let out = tehas(backend, name, &["limit", "clear"]).await?;
    if !out.ok() {
        return Err(format!("tehas limit clear: {}", out.failure()));
    }
    say("undrained: the loop sets its limits again");
    Ok(())
}

/// Fail unless the factory holds a drain and no cycle runs.
async fn drained<B: Backend>(backend: &B, name: &str) -> Result<(), String> {
    let not = || format!("not drained: run industry factory drain {name} first");
    let out = tehas(backend, name, &["status", "--json"]).await?;
    if !out.ok() {
        return Err(format!("tehas status: {}", out.failure()));
    }
    let s = Status::parse(&String::from_utf8_lossy(&out.stdout))
        .map_err(|e| format!("tehas status: {e}"))?;
    if !s.limit.lasts() || s.limit.cycles != Some(0) {
        return Err(not());
    }
    // The status is the last poll's. tehas drain reads the cycles now, and
    // with the drain already held it changes nothing.
    let out = tehas(backend, name, &["drain", "--json"]).await?;
    if !matches!(out.status, Some(0 | 1)) {
        return Err(format!("tehas drain: {}", out.failure()));
    }
    let d = Drain::parse(&String::from_utf8_lossy(&out.stdout))
        .map_err(|e| format!("tehas drain: {e}"))?;
    if !d.drained {
        return Err(format!("cycles still run: {}", issues(&d.running)));
    }
    Ok(())
}

fn incus<R: Runner>(runner: &R, args: &[&str]) -> Result<(), String> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let out = runner.ask("incus", &args).map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(format!("incus {}: {}", args[0], out.failure()));
    }
    Ok(())
}

/// Start the factory's machine. A drain held before it stopped still holds.
pub fn start<R: Runner>(runner: &R, name: &str, say: &mut impl FnMut(&str)) -> Result<(), String> {
    match machine(runner, name)? {
        Machine::Missing => Err(format!(
            "no machine: run industry factory create {name} first"
        )),
        Machine::Running => {
            say("already running");
            Ok(())
        }
        Machine::Stopped => {
            incus(runner, &["start", name])?;
            say("started; a drain it held still holds until undrain");
            Ok(())
        }
    }
}

/// Stop the factory's machine, once it is drained.
pub async fn stop<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    match machine(runner, name)? {
        Machine::Missing => Err("no machine".to_owned()),
        Machine::Stopped => {
            say("already stopped");
            Ok(())
        }
        Machine::Running => {
            drained(backend, name).await?;
            incus(runner, &["stop", name])?;
            say("stopped");
            Ok(())
        }
    }
}

/// Delete the factory's stopped machine. On Incus the disk is the
/// container's own, so it cannot be kept: `delete_disk` says the owner
/// asked for it to go too.
pub fn destroy<R: Runner>(
    runner: &R,
    name: &str,
    delete_disk: bool,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if !delete_disk {
        return Err(
            "on incus the disk goes with the machine: say --delete-disk to destroy both".to_owned(),
        );
    }
    match machine(runner, name)? {
        Machine::Missing => {
            say("no machine; nothing to destroy");
            Ok(())
        }
        Machine::Running => Err(format!(
            "the machine runs: drain and stop it first (industry factory stop {name})"
        )),
        Machine::Stopped => {
            incus(runner, &["delete", name])?;
            say("destroyed, with its disk");
            Ok(())
        }
    }
}
