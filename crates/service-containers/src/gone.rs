//! An annex that the settings no longer run on this host: its entry is taken
//! out, or its release with its slot. Its container goes first and its guard
//! at the proxy last, so [`stop`] is asked where the names are written, before
//! they are (#3224).
//!
//! The settings no longer name such an annex, so a record does: written
//! before its container is launched, and taken away when the container is
//! stopped, its network card is out and the guard is gone. A run that is cut off finds it again. The
//! records are read first, and the host is asked only when one names an annex
//! that is not to run, or when they can't be read.

use std::io::ErrorKind;
use std::path::PathBuf;

use provision::create::Runner;
use provision::layout::{Layout, Loaded};
use provision::{Fault, MachineState, Machines, Presence, Target};

use settings::Settings;
use settings::view::annex::registered;

use crate::names;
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

/// Stops the container of each annex that is not one of `kept`, and takes its
/// network card out, so the slot can be given to another at once and a start
/// by hand brings nothing back that the proxy no longer guards. What is in it
/// stays, for a person to look at and delete. One that is stopped with no
/// card is done already, and nothing is said of it.
pub(crate) fn stop<R: Runner>(
    r: &R,
    l: &Layout,
    kept: &[&str],
    say: &mut impl FnMut(&str),
) -> Result<Stopped, String> {
    let records = left(l, kept);
    if records.as_ref().is_some_and(Vec::is_empty) {
        return Ok(Stopped(Vec::new()));
    }
    let made = r
        .machines()
        .annexes()
        .map_err(|f| format!("which containers were made for an annex: {f}"))?;
    for own in made.into_iter().filter(|own| !kept.contains(&own.name())) {
        let name = own.name();
        let of = |f: Fault| {
            format!(
                "annex {name}: the settings no longer run it, but its container could not be \
                 stopped and taken off the network, so the proxy's names stay as they are: {f}. \
                 Run this again; if it fails again, delete the container with incus delete \
                 --force {name} when nobody needs what it holds"
            )
        };
        let t = Target::Service(own);
        let m = r.machines();
        // Whatever else its state is, it is not stopped.
        let runs = m.state(&t) != Ok(Presence::Stopped);
        if runs {
            m.stop_hard(&t).map_err(of)?;
        }
        if m.unplug(&t).map_err(of)? || runs {
            say(&format!(
                "annex {name}: the settings no longer run it, so its container is stopped, has \
                 no network any more, and its address is free. What it holds stays in it; when \
                 nobody needs that, delete it with incus delete {name}"
            ));
        }
    }
    Ok(Stopped(records.unwrap_or_default()))
}

/// The annexes the settings run on this host, each of which has a slot there.
/// Obeya is not among them, and has no record.
pub(crate) fn kept(s: &Settings) -> Vec<&'static str> {
    let here = |name| registered(s, name).is_some_and(|a| a.slot.is_some());
    let names = s.registry.iter().map(|spec| spec.name);
    names.filter(|name| here(name)).collect()
}

/// For an apply, which comes to no annex the settings do not have: when one
/// they no longer run has a record, the names are written, which stops its
/// container first. On a host with no names it is stopped alone. A host that
/// never had one is asked nothing.
pub fn apply<R: Runner>(
    r: &R,
    l: &Layout,
    loaded: &Loaded,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let kept = kept(&loaded.settings);
    if left(l, &kept).is_some_and(|old| old.is_empty()) {
        return Ok(());
    }
    let answers = provision::layout::load(l).map_err(Stop::Settings)?;
    if answers.is_some_and(|a| a.names.is_some()) {
        return crate::workshop::names_again(r, l, loaded, say);
    }
    let _alone = names::settled(l, None, loaded, say)?;
    stop(r, l, &kept, say)
        .and_then(Stopped::forget)
        .map_err(Stop::Failed)
}
