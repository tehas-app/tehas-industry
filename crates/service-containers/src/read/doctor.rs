//! What `industry doctor` says of the factories' reads: the host's own part and
//! the workshop's, and for each factory its record and what the last pass saw. No
//! factory is asked. Each line has one next step, and there is none for a factory
//! that is read by MCP and has nothing else.

use std::fs;

use chrono::TimeDelta;
use factory_read::{Facts, Fault, Mark, PORT, Record, RecordError, Road, facts};
use provision::create::{Runner, takes_reads};
use provision::layout::{Layout, READ_FORWARD, READ_FORWARD_PORT};
use provision::{Machines, Service, Target};
use settings::Settings;

use super::words::{By, NEXT, NO_MARK, anew, keys_left, line, long, once, time, told};
use super::{ContainerKeys, SHOWN, is_here, known, over_https};
use crate::fence;

/// Has the hourly pass look now.
const PASS_NOW: &str = "sudo systemctl start industry-read-pass.service";
/// Where the pass says what keeps it from its end, with the step for that.
const WHY: &str = "journalctl -u industry-read-pass.service where this line stays, which says why";
const CREATE: &str = "sudo industry workshop create";
/// The hourly pass has not looked for so long that it does not run.
const LATE: TimeDelta = TimeDelta::hours(3);

/// What the workshop's container lacks to read a factory over HTTPS, a line
/// each. It must run.
pub(super) fn workshop_problems<R: Runner>(
    r: &R,
    machines: &impl Machines,
    l: &Layout,
) -> Vec<String> {
    let on = Target::Service(Service::Workshop);
    let mut out = Vec::new();
    let mut lacks = |what: &str| out.push(format!("{what}. {NEXT}{CREATE}"));
    match provision::address_held(machines, &on) {
        Ok(Some(_)) => {}
        Ok(None) => lacks(
            "the workshop's container is not held to one address, by which the way to the \
             factories' read ports knows it",
        ),
        Err(why) => lacks(&format!(
            "the host does not say the address of the workshop's container: {why}"
        )),
    }
    let is_shown = machines.shown(&on).is_ok_and(|shown| {
        shown.is_some_and(|(from, to)| from.as_path() == l.read_records() && to.as_str() == SHOWN)
    });
    if !is_shown {
        lacks("the workshop's container is not shown how each factory is read");
    }
    if !fence::has_open(r, READ_FORWARD_PORT).unwrap_or(false) {
        lacks(&format!(
            "the workshop's network fence does not let its sessions reach port \
             {READ_FORWARD_PORT}, the way to the factories' read ports"
        ));
    }
    if !l.units().join(READ_FORWARD).exists() {
        lacks(&format!("{READ_FORWARD} is not on this host"));
    }
    out
}

/// The lines on the factories' reads, those that are wrong and those that are
/// only good to know.
pub fn doctor<R: Runner>(
    r: &R,
    machines: &impl Machines,
    l: &Layout,
    s: &Settings,
) -> (Vec<String>, Vec<String>) {
    told_by(r, machines, l, s, Mark::of_this_host)
}

/// [`doctor`] on a host whose mark is what `mark` gives. Without one no pass runs.
pub(super) fn told_by<R: Runner>(
    r: &R,
    machines: &impl Machines,
    l: &Layout,
    s: &Settings,
    mark: impl FnOnce() -> Option<Mark>,
) -> (Vec<String>, Vec<String>) {
    let (mut wrong, mut notes) = (Vec::new(), Vec::new());
    let first = s.factories.keys().next().map_or("", String::as_str);
    let names = match known(l) {
        Ok(names) => names,
        Err(why) => {
            wrong.push(format!(
                "{why}. {NEXT}move that file to another folder, then sudo industry read first \
                 {first}"
            ));
            None
        }
    };
    let https = over_https(l);
    // Where nothing of it is here either, the next pull of the settings makes both.
    if names.is_none() && wrong.is_empty() && !s.factories.is_empty() && is_here(l) {
        let next = match https.is_empty() && !l.read_factories().exists() {
            true => "sudo industry init --units-only".to_owned(),
            false => format!("sudo industry read first {first}"),
        };
        wrong.push(format!(
            "{} is not there, so a factory whose record was lost is not told from a new one. \
             {NEXT}{next}",
            l.read_known().display()
        ));
    }
    if !https.is_empty() {
        wrong.extend(host_problems(r, machines, l));
        if mark().is_none() {
            wrong.push(NO_MARK.to_owned());
        }
    }
    let list = fs::read_to_string(l.read_factories()).unwrap_or_default();
    // One whose record cannot be read has a line of its own below.
    let has_right = |name: &str| match facts(&l.read_records(), name).road {
        Ok(road) => road != Road::Mcp,
        Err(_) => s.factories.contains_key(name),
    };
    let strays = list
        .lines()
        .filter(|at| !at.split_once(".incus ").is_some_and(|(n, _)| has_right(n)));
    let strays = strays.count();
    if strays > 0 {
        wrong.push(format!(
            "{} leads to {strays} read port{} of no factory that is read over HTTPS. {NEXT}{PASS_NOW}",
            l.read_factories().display(),
            if strays == 1 { "" } else { "s" }
        ));
    }
    // A host that never led a factory to HTTPS has no list, and no key either.
    let has_keys = l.read_factories().exists() && fence::runs(r);
    let shown = s.workshop.as_ref().map_or(&[][..], |w| &w.factories);
    for (name, f) in &s.factories {
        let facts = facts(&l.read_records(), name);
        match &facts.road {
            Ok(Road::Mcp) => {
                let has_reads = takes_reads(&f.tag, &r.kit_words());
                // Without the interface no key is good there, and no pass can remove one.
                let has_left = || {
                    has_reads && Record::has_first_step(&l.read_records(), name)
                        || has_keys && ContainerKeys(machines).has_any(name)
                };
                if has_left() {
                    let what = "it is read by MCP, and keys to its read port may have been left \
                                by a step that was cut off";
                    let next = match Record::may_land(&l.read_records(), name, facts.now) {
                        // No pass ends it before.
                        true => format!(
                            "wait ten minutes, in which one more key may land there, then {PASS_NOW}"
                        ),
                        false => format!("{PASS_NOW}, then {WHY}"),
                    };
                    wrong.push(line(name, what, &next));
                }
                if shown.contains(name) && has_reads {
                    let what = "it can be read over HTTPS, and is read by MCP";
                    let next = format!("sudo industry read on {name}, when you want it so");
                    notes.push(line(name, what, &next));
                }
            }
            Ok(Road::Https(_)) => {
                wrong.extend(of_https(l, name, &facts));
                wrong.extend(of_the_way(machines, name, &list));
            }
            // It never had one, or that is not known: said once, above.
            Err(RecordError::Missing) if names.as_ref().is_none_or(|n| !n.contains(name)) => {
                if names.is_some() {
                    let what = "nothing says how it is read, so it is not read";
                    wrong.push(line(name, what, "sudo industry init --units-only"));
                } else if is_here(l) {
                    wrong.extend(keys_left(&l.read_records(), name, &[]));
                }
            }
            Err(e) => {
                let said = told(&l.read_records(), name, &Fault::Record(e.clone()), By::Pass);
                wrong.push(said.replacen(
                    &format!(". {NEXT}"),
                    &format!(", so it is not read. {NEXT}"),
                    1,
                ));
                wrong.extend(keys_left(&l.read_records(), name, &[]));
            }
        }
    }
    (wrong, notes)
}

/// The host's and the workshop's part, on a host with a factory over HTTPS. The
/// timer of the pass is with the units that the host runs.
fn host_problems<R: Runner>(r: &R, machines: &impl Machines, l: &Layout) -> Vec<String> {
    let mut out = Vec::new();
    // A workshop that does not run is told by its own line.
    if fence::runs(r) {
        out.extend(workshop_problems(r, machines, l));
    }
    let active = argv_owners::systemd_argv("is-active", &["--quiet"], READ_FORWARD);
    let args: Vec<String> = active[1..].iter().map(|a| (*a).to_owned()).collect();
    if l.units().join(READ_FORWARD).exists() && !r.ask(active[0], &args).is_ok_and(|o| o.ok()) {
        out.push(format!(
            "{READ_FORWARD} is not running, so the workshop reads no factory over HTTPS \
             (journalctl -u {READ_FORWARD}). {NEXT}sudo industry init"
        ));
    }
    out
}

/// A factory of HTTPS by its record and the last pass, and the keys that may be left there
/// whatever that pass saw.
fn of_https(l: &Layout, name: &str, facts: &Facts) -> Vec<String> {
    let (mut out, shown) = of_its_reads(l, name, facts);
    out.extend(keys_left(&l.read_records(), name, shown));
    out
}

/// The lines on its reads, and the faults that have one.
fn of_its_reads<'f>(l: &Layout, name: &str, facts: &'f Facts) -> (Vec<String>, &'f [Fault]) {
    let records = l.read_records();
    let Ok(Road::Https(road)) = &facts.road else {
        return (Vec::new(), &[]);
    };
    let last = facts.last.as_ref();
    let faults = last.map_or(&[][..], |last| &last.faults);
    let said = |fault: &Fault| told(&records, name, fault, By::Pass);
    // What stopped its readers comes first, and is the one line.
    let stopped = match (&road.pin, &road.waiting) {
        (Some(_), _) if facts.is_compared == Some(true) => None,
        (Some(_), _) => Some(format!(
            "it is not read, as its record agreed with it last at {}, and that is good for three \
             days",
            time(road.compared)
        )),
        (None, Some(_)) => Some(
            "it is not read, as its port has not shown the certificate that a person said yes to"
                .to_owned(),
        ),
        (None, None) => {
            let what = "it is not read, as the certificate that its record had is not its own any \
                        more";
            let next =
                format!("sudo industry read learn {name}, then sudo industry read keys {name}");
            return (vec![line(name, what, &next)], &[]);
        }
    };
    if let Some(stopped) = stopped {
        let line = match faults.first() {
            Some(fault) => {
                let said = said(fault);
                let own = said
                    .strip_prefix(&format!("factory {name}: "))
                    .unwrap_or(&said);
                format!("factory {name}: {stopped}. The last pass: {own}")
            }
            None => line(name, &stopped, PASS_NOW),
        };
        return (vec![line], &faults[..faults.len().min(1)]);
    }
    let mut out = once(faults.iter().map(said).collect());
    let since = facts.now - last.map_or(road.compared, |last| last.at.max(road.compared));
    if since > LATE {
        let what = format!("no hourly pass has looked at its reads for {}", long(since));
        out.push(line(name, &what, PASS_NOW));
    }
    (out, faults)
}

/// Whether the forwarder's `list` leads to the factory's machine as it is now.
fn of_the_way(machines: &impl Machines, name: &str, list: &str) -> Option<String> {
    let on = Target::of(name).ok()?;
    match provision::address_held(machines, &on) {
        Ok(Some(at)) => {
            let want = format!("{name}.incus {at}:{PORT}");
            (!list.lines().any(|have| have == want)).then(|| {
                let what = "the way to its read port is not in the forwarder's list";
                line(name, what, PASS_NOW)
            })
        }
        Ok(None) => {
            let what = "its machine is not held to one address, so the workshop does not reach its \
                        read port";
            Some(line(name, what, &anew(name)))
        }
        Err(why) => Some(line(
            name,
            &format!("the host does not say the address of its machine: {why}"),
            &format!("sudo industry factory create {name}, where there is no machine"),
        )),
    }
}
