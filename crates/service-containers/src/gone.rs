//! An annex that the settings no longer run on this host, or no longer at the
//! address it has: its entry is taken out, or its release with its slot, or
//! its slot is another. Its container goes first and its guard
//! at the proxy last, so [`stop`] is asked where the names are written, before
//! they are (#3224).
//!
//! The settings no longer name such an annex, so a record does: written
//! before its container is launched, and taken away when the container is
//! stopped, its network card is out and the guard is gone. A run that is cut
//! off finds it again. The records are read first, and the host is asked which
//! containers it has only when one names an annex that is not to run, or when
//! they can't be read. Where the container of each annex that does run is, the
//! host is asked each time.

use std::io::ErrorKind;
use std::path::PathBuf;

use provision::create::Runner;
use provision::layout::{Layout, Loaded};
use provision::{Fault, MachineState, Machines, Presence, Service, Target};

use crate::names::{self, Annex};
use crate::whose::not_its_own;
use crate::workshop::Stop;

/// Records, before it is done, that the container of the annex `name` is
/// launched on this host. On the disk when this returns. Under the lock of the
/// names, and refused when the settings changed since `loaded`: a run that
/// stops what they no longer run takes the record away under the same lock,
/// so none goes that this one has just written.
pub fn launched(
    l: &Layout,
    loaded: &Loaded,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let _alone = names::settled(l, None, loaded, say)?;
    record(l, name).map_err(Stop::Failed)
}

/// Records it again once it is up, whatever the settings say by now: a run
/// that found the annex taken out, and no container yet, forgot the first.
pub(crate) fn is_up(l: &Layout, name: &str, say: &mut impl FnMut(&str)) -> Result<(), Stop> {
    let _alone = names::alone(l, names::WAIT, say).map_err(Stop::Failed)?;
    record(l, name).map_err(Stop::Failed)
}

fn record(l: &Layout, name: &str) -> Result<(), String> {
    let dir = l.annex_containers();
    let sync = |p: &std::path::Path| std::fs::File::open(p)?.sync_all();
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join(name), ""))
        .and_then(|()| sync(&dir.join(name)))
        .and_then(|()| sync(&dir))
        .and_then(|()| dir.parent().map_or(Ok(()), sync))
        .map_err(|e| {
            format!(
                "record the container of annex {name}: {}: {e}",
                dir.display()
            )
        })
}

/// The records of annexes that are not one of `kept`; None when they can't
/// be read, and the host is to be asked.
fn left(l: &Layout, kept: &[&str]) -> Option<Vec<PathBuf>> {
    let files = match std::fs::read_dir(l.annex_containers()) {
        Ok(files) => files,
        Err(e) if e.kind() == ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut out = Vec::new();
    for f in files {
        let f = f.ok()?;
        // No record is a folder or a link.
        if !f.file_type().ok()?.is_file() {
            continue;
        }
        if !kept.iter().any(|k| f.file_name() == *k) {
            out.push(f.path());
        }
    }
    Some(out)
}

/// What [`stop`] was done for, whose records go once their guards are gone.
#[must_use]
pub(crate) struct Stopped(Vec<PathBuf>);

impl Stopped {
    pub(crate) fn forget(self) -> Result<(), String> {
        for p in self.0 {
            match std::fs::remove_file(&p) {
                Err(e) if e.kind() != ErrorKind::NotFound => {
                    return Err(format!(
                        "forget the container of an annex that is stopped: {}: {e}",
                        p.display()
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// The annexes of `annexes` whose container is pinned to another address than
/// their slot stands for now, or has the profile's card, as one whose own was
/// taken out by a run that was cut off. The guard of the old address goes with
/// the next write of the names, and another annex may get it in the same
/// apply. A machine that is not the annex's own is left to the apply, which
/// refuses it.
fn moved<R: Runner>(r: &R, annexes: &[Annex]) -> Result<Vec<Service>, String> {
    let mut out = Vec::new();
    for a in annexes {
        let Some(own) = Service::annex(&a.spec) else {
            continue;
        };
        let t = Target::Service(own);
        let unread = |why: String| {
            format!(
                "which address the container of annex {} has: {why}. The proxy's names stay as \
                 they are; run this again",
                own.name()
            )
        };
        let of = |f: Fault| unread(f.to_string());
        if !r.machines().exists(&t).map_err(of)?
            || not_its_own(r, &a.spec).map_err(unread)?.is_some()
        {
            continue;
        }
        let nic = r.machines().nic(&t).map_err(of)?;
        if nic.is_none_or(|n| n.ipv4.is_some_and(|at| at != a.address)) {
            out.push(own);
        }
    }
    Ok(out)
}

/// Stops the container of each annex that is not one of `annexes`, or is
/// pinned to another address than there or has the profile's card, and takes
/// its network card out, so
/// the slot can be given to another at once and a start by hand brings
/// nothing back that the proxy no longer guards. What is in it stays. One
/// that is stopped with no card is done already, and nothing is said of it.
pub(crate) fn stop<R: Runner>(
    r: &R,
    l: &Layout,
    annexes: &[Annex],
    say: &mut impl FnMut(&str),
) -> Result<Stopped, String> {
    let kept = names_of(annexes);
    for own in moved(r, annexes)? {
        let name = own.name();
        let why = "its container is not at the address its slot stands for";
        let cure = format!("stop the container with incus stop --force {name} and run this again");
        if off_the_network(r, own, why, &cure)? {
            say(&format!(
                "annex {name}: {why}, so it is stopped until industry annex apply {name} starts \
                 it there. What it holds stays in it"
            ));
        }
    }
    let records = left(l, &kept);
    if records.as_ref().is_some_and(Vec::is_empty) {
        return Ok(Stopped(Vec::new()));
    }
    let made = r
        .machines()
        .annexes()
        .map_err(|f| format!("which containers were made for an annex: {f}"))?;
    for own in made.into_iter().filter(|own| !kept.contains(&own.name())) {
        let name = own.name();
        let why = "the settings no longer run it";
        let cure = format!(
            "delete the container with incus delete --force {name} when nobody needs what it holds"
        );
        if off_the_network(r, own, why, &cure)? {
            say(&format!(
                "annex {name}: {why}, so its container is stopped, has no network any more, and \
                 its address is free. What it holds stays in it; when nobody needs that, delete \
                 it with incus delete {name}"
            ));
        }
    }
    Ok(Stopped(records.unwrap_or_default()))
}

/// The container of the annex `own` stopped, with its network card taken out.
/// False when it was so already. `cure` is what a person does when it fails
/// each time.
fn off_the_network<R: Runner>(r: &R, own: Service, why: &str, cure: &str) -> Result<bool, String> {
    let name = own.name();
    let of = |f: Fault| {
        format!(
            "annex {name}: {why}, but its container could not be stopped and taken off the \
             network, so the proxy's names stay as they are: {f}. Run this again; if it fails \
             again, {cure}"
        )
    };
    let t = Target::Service(own);
    let m = r.machines();
    // Whatever else its state is, it is not stopped.
    let runs = m.state(&t) != Ok(Presence::Stopped);
    if runs {
        m.stop_hard(&t).map_err(of)?;
    }
    Ok(m.unplug(&t).map_err(of)? || runs)
}

fn names_of(annexes: &[Annex]) -> Vec<&'static str> {
    annexes.iter().map(|a| a.spec.name).collect()
}

/// For an apply, before the annexes it is for: when one that the settings no
/// longer run has a record, or one has moved, the names are written, which
/// stops its container first. So an annex can be given the slot of another in
/// one apply. On a host with no names it is stopped alone. A host that never
/// had one is asked nothing.
pub fn apply<R: Runner>(
    r: &R,
    l: &Layout,
    held: &crate::workshop::Alone,
    loaded: &Loaded,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let s = &loaded.settings;
    // The bridge is asked only for an annex with an address there.
    let annexes = match s.registry.iter().any(|spec| {
        settings::view::annex::registered(s, spec.name).is_some_and(|a| a.slot.is_some())
    }) {
        true => Annex::of(s, settings::bridge::bridge(s).map_err(Stop::Settings)?.0),
        false => Vec::new(),
    };
    let none_left = left(l, &names_of(&annexes)).is_some_and(|old| old.is_empty());
    if none_left && moved(r, &annexes).map_err(Stop::Failed)?.is_empty() {
        return Ok(());
    }
    let answers = provision::layout::load(l).map_err(Stop::Settings)?;
    if answers.is_some_and(|a| a.names.is_some()) {
        if s.workshop.is_some() {
            crate::workshop::stop_unhandled(r, false, &mut false, say)?;
        }
        return crate::workshop::names_again(r, l, held, loaded, say);
    }
    let _alone = names::settled(l, None, loaded, say)?;
    stop(r, l, &annexes, say)
        .and_then(Stopped::forget)
        .map_err(Stop::Failed)
}
