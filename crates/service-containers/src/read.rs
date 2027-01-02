//! How the host keeps the factories' reads: the first record of each
//! ([`first_records`]) and the list that the forwarder reads ([`write_list`]).
//! The record's form and the steps to HTTPS are factory-read's.
//!
//! A record is written for a factory once. Whoever has had one is in
//! [`Layout::read_known`], in a folder of its own: a record that is missing
//! then was lost, and reading stops until a person comes. It is never made
//! anew here.

mod doctor;
mod files;
mod leave;
mod pass;
mod person;
mod place;
mod words;

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::net::Ipv4Addr;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use ::files::{Held, Lock, Locked};
use chrono::{DateTime, Utc};
use factory_read::{Before, PORT, Record, RecordError, Road, Writing};
use provision::create::{MachineAct, Runner, Step, run_steps};
use provision::layout::{Layout, READ_FORWARD, read_forward_unit};
use provision::{GuestPath, HostPath, Machines, Service, Target};

pub use doctor::doctor;
use files::files_out;
pub use leave::{is_here, leave, led_back, moved_back, over_https};
pub use pass::{Pass, pass};
pub use person::{Ask, Commands, Waits};
pub use place::{ContainerKeys, keys_folder};
pub use words::NO_MARK;

/// Every program reads what is here, and root alone writes it.
const FOLDER_MODE: u32 = 0o755;
const FILE_MODE: u32 = 0o644;
/// How long another writer of the list is waited for.
const WAIT: Duration = Duration::from_secs(30);
const STEP: Duration = Duration::from_millis(100);

/// Where the workshop's container has the records, as the host's folder is.
pub const SHOWN: &str = "/var/lib/industry-read/records";
/// The folder there with nothing else in it, which no session of a factory sees.
pub(crate) const IN_CONTAINER: &str = "/var/lib/industry-read";

/// Where the container has the folder with the record of `factory`, which is all
/// that a session of it is shown.
pub(crate) fn record_shown(factory: &str) -> String {
    Record::folder(Path::new(SHOWN), factory)
        .display()
        .to_string()
}

/// Taken after a factory's [`Writing`] and never before one.
fn lock(l: &Layout) -> Result<Held, String> {
    let lock = Lock::new().mode(0o600).refuse_links().wait(WAIT, STEP);
    let held = lock.take_as(&l.read_lock(), "industry");
    held.map_err(|e| match e {
        Locked::Held(_) => "another command is writing how the factories are read".to_owned(),
        Locked::Failed(why) => why,
    })
}

fn at(path: &Path, why: impl std::fmt::Display) -> String {
    format!("{}: {why}", path.display())
}

/// Writes `text` where the file does not say so already.
fn put(path: &Path, text: &str) -> Result<(), String> {
    if fs::read_to_string(path).is_ok_and(|have| have == text) {
        return Ok(());
    }
    ::files::write_atomic(path, text.as_bytes(), FILE_MODE).map_err(|e| at(path, e))
}

/// The factories that ever had a record, or none where nothing was written yet.
fn known(l: &Layout) -> Result<Option<BTreeSet<String>>, String> {
    let path = l.read_known();
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(at(&path, e)),
    };
    let whole = text.is_empty() || text.ends_with('\n');
    let names: BTreeSet<String> = text.lines().map(str::to_owned).collect();
    match whole && names.iter().all(|name| settings::is_name(name)) {
        true => Ok(Some(names)),
        false => Err(at(&path, "it is damaged")),
    }
}

fn put_known(l: &Layout, names: &BTreeSet<String>) -> Result<(), String> {
    let text: String = names.iter().map(|name| format!("{name}\n")).collect();
    let path = l.read_known();
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|e| at(folder, e))?;
    }
    put(&path, &text)?;
    // Or a cut of the power brings a name back whose record is gone, or takes
    // one away whose record is there.
    let folder = path.parent().unwrap_or(Path::new("/"));
    fs::File::open(folder)
        .and_then(|folder| folder.sync_all())
        .map_err(|e| at(folder, e))
}

/// The names of the factories whose records are in the folder.
fn recorded(l: &Layout) -> Result<Vec<String>, String> {
    let folder = l.read_records();
    let names = Record::all(&folder).map_err(|e| at(&folder, e))?;
    Ok(names.into_iter().filter(|n| settings::is_name(n)).collect())
}

/// The factories in the forwarder's list.
fn listed(l: &Layout) -> Vec<String> {
    let text = fs::read_to_string(l.read_factories()).unwrap_or_default();
    let names = text.lines().filter_map(|line| line.split_once(".incus "));
    let names = names.map(|(name, _)| name).filter(|n| settings::is_name(n));
    names.map(str::to_owned).collect()
}

/// The folders and an empty [`Layout::read_known`], on a host that has none of
/// it. Where a factory is read over HTTPS already it was lost, and then no
/// factory gets a record here.
fn begin(l: &Layout, now: DateTime<Utc>) -> Result<(), String> {
    let _held = lock(l)?;
    if known(l)?.is_some() {
        return Ok(());
    }
    let records = l.read_records();
    let is_mcp = |name: &String| {
        let record = Record::read(&records, name, now);
        record.is_ok_and(|record| *record.road() == Road::Mcp)
    };
    let list = fs::read(l.read_factories()).unwrap_or_default();
    if !list.is_empty() || !recorded(l)?.iter().all(is_mcp) {
        return Err(at(
            &l.read_known(),
            "it was lost, and factories are read over HTTPS here. No record of how a factory is \
             read was written",
        ));
    }
    folders(l)?;
    put_known(l, &BTreeSet::new())
}

/// The folder of the records and the one that it is in.
fn folders(l: &Layout) -> Result<(), String> {
    let records = l.read_records();
    for folder in records.parent().into_iter().chain([&*records]) {
        fs::create_dir_all(folder)
            .and_then(|()| fs::set_permissions(folder, fs::Permissions::from_mode(FOLDER_MODE)))
            .map_err(|e| at(folder, e))?;
    }
    Ok(())
}

/// Gives each of `factories` that never had a record its first, which says that
/// its reads go by MCP, as they did. It is for the settings' factories after an
/// upgrade, and for one that is about to be made. What went wrong comes back, a
/// line for each factory: it stops no other.
///
/// The record is written before the name: cut off between, the next run finds a
/// sound record and adds the name. The other way round it would be taken for
/// lost.
pub fn first_records<'a>(l: &Layout, factories: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let now = Utc::now();
    let known = begin(l, now).and_then(|()| known(l));
    let known = match known {
        Ok(known) => known.unwrap_or_default(),
        Err(why) => return vec![why],
    };
    let new = factories.into_iter().filter(|name| !known.contains(*name));
    let failed = new.filter_map(|name| {
        let why = first_record(l, name, now).err()?;
        Some(format!("factory {name}: {why}"))
    });
    failed.collect()
}

fn first_record(l: &Layout, factory: &str, now: DateTime<Utc>) -> Result<(), String> {
    let held = Writing::take_now(&l.read_records(), factory).map_err(|e| e.to_string())?;
    let _list = lock(l)?;
    let mut names = known(l)?.ok_or("the names of those with a record were just lost")?;
    if names.contains(factory) {
        return Ok(());
    }
    // Its name is not among those that ever had a record.
    match Record::first_mcp(&held, Before::NoKey, now) {
        Ok(()) => {}
        Err(RecordError::Stands) => {
            held.record(now).map_err(|e| e.to_string())?;
        }
        Err(e) => return Err(e.to_string()),
    }
    names.insert(factory.to_owned());
    put_known(l, &names)
}

/// Whether the host still has something of how `factory` was read, and no sound
/// record of it that says MCP: a destroy that was cut off leaves the name alone,
/// and a factory made then would never be read.
pub fn is_left_over(l: &Layout, factory: &str) -> Result<bool, String> {
    match Record::read(&l.read_records(), factory, Utc::now()) {
        Ok(record) => Ok(*record.road() != Road::Mcp),
        Err(RecordError::Missing) => Ok(known(l)?.is_some_and(|names| names.contains(factory))),
        Err(_) => Ok(true),
    }
}

/// Forgets how `factory` was read, once its machine is destroyed. It goes by all
/// that may be left: the name, the record, the line of the list and the files in
/// the container. The name goes last: cut off before, the same command again
/// does the rest. Names that were lost are not begun anew here. `project` is that
/// of `machines`, for what a person is told to run.
pub async fn gone(
    l: &Layout,
    machines: &(impl Machines + Sync),
    project: Option<&str>,
    factory: &str,
) -> Result<Vec<String>, String> {
    let records = l.read_records();
    // The names and the records may both be lost while the rest is there.
    if known(l)?.is_none() && !is_here(l) && !l.read_factories().exists() {
        return Ok(Vec::new());
    }
    let left = Record::may_have_keys(&records, factory, Utc::now());
    let left = [(factory.to_owned(), left)];
    let mut said = Vec::new();
    // The records' folder may be lost and the rest be there.
    let held = match records.exists() {
        true => Some(Writing::take(&records, factory).await),
        false => None,
    };
    let held = held.transpose().map_err(|e| e.to_string())?;
    match held {
        Some(_) => said.extend(write_list(l, machines, But::Without(factory), Utc::now())?),
        None => line_out(l, factory)?,
    }
    said.extend(files_out(machines, project, &left, Instant::now));
    if let Some(held) = held {
        Record::remove(held).map_err(|e| e.to_string())?;
    }
    let _list = lock(l)?;
    if let Some(mut names) = known(l)?
        && names.remove(factory)
    {
        put_known(l, &names)?;
    }
    Ok(said)
}

/// Takes the line of `factory` out of the list, and leaves the others as they
/// are. The records are lost where this is needed: a list made of them would be
/// empty, and nothing would tell any more that factories were read over HTTPS.
fn line_out(l: &Layout, factory: &str) -> Result<(), String> {
    let _held = lock(l)?;
    let path = l.read_factories();
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(at(&path, e)),
    };
    let own = format!("{factory}.incus ");
    let kept = text
        .split_inclusive('\n')
        .filter(|line| !line.starts_with(&own));
    put(&path, &kept.collect::<String>())
}

/// Whether the record of `factory` says HTTPS.
pub fn is_https(l: &Layout, factory: &str) -> bool {
    let record = Record::read(&l.read_records(), factory, Utc::now());
    record.is_ok_and(|record| matches!(record.road(), Road::Https(_)))
}

/// What the workshop's container needs to read a factory over HTTPS, once it
/// runs: it is held to the one address by which the forwarder knows it, and it
/// is shown the records as the host writes them. A copy would be older than
/// what the host does next. Nothing is read otherwise than before by this.
///
/// The `factories` of the settings have their first records before the
/// container sees the folder. One that has none stops itself alone.
/// An address that cannot be held stops nothing that worked before.
pub(crate) fn way_in<'a, R: Runner>(
    r: &R,
    l: &Layout,
    factories: impl IntoIterator<Item = &'a str>,
    bridge: Ipv4Addr,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    for why in first_records(l, factories) {
        say(&why);
    }
    // Whatever a run before this one left in the list is put right.
    if !over_https(l).is_empty() {
        let said = write_list(l, &r.machines(), But::None, Utc::now())?;
        said.iter().for_each(|line| say(line));
    }
    let on = Target::Service(Service::Workshop);
    let anew = "stop its container and start it again, then sudo industry workshop create";
    match provision::hold_address(r, &on, bridge, anew) {
        Ok(workshop) => forwarder(r, l, bridge, workshop, say)?,
        Err(why) => say(&format!(
            "{why}. The workshop works on; it does not read a factory over HTTPS until that is done"
        )),
    }
    let from = HostPath::new(&l.read_records()).map_err(|e| e.to_string())?;
    let at = GuestPath::new(SHOWN).map_err(|e| e.to_string())?;
    let show = MachineAct::Show { from, at };
    let what = "show the container how each factory is read";
    run_steps(r, &[Step::machine(what, on.name(), show)], say)
}

/// The forwarder's unit, for the container at `workshop`. It is written, and
/// neither read by systemd nor started: a person's first yes does both. Where a
/// factory is in its list there was one, and it is read and started again
/// whatever changed: its program may be another now, and a run that was cut off
/// may have written it. The readers connect anew.
fn forwarder<R: Runner>(
    r: &R,
    l: &Layout,
    bridge: Ipv4Addr,
    workshop: Ipv4Addr,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let unit = l.units().join(READ_FORWARD);
    crate::names::put(&unit, &read_forward_unit(l, bridge, workshop))?;
    let list = fs::read(l.read_factories()).unwrap_or_default();
    if list.is_empty() {
        return Ok(());
    }
    let read = argv_owners::systemd_argv_no_unit("daemon-reload", &[]);
    let again = argv_owners::systemd_argv("try-restart", &[], READ_FORWARD);
    let steps = [
        step("systemd: read the units", &read),
        step("restart the way to the read ports", &again),
    ];
    run_steps(r, &steps, say)
}

/// `words` run on the host.
fn step(what: &str, words: &[&'static str]) -> Step {
    let args = words[1..].iter().map(|w| (*w).to_owned()).collect();
    Step::new(what, words[0], args)
}

/// The one factory for which the list is not what its record says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum But<'a> {
    None,
    /// It is about to be read over HTTPS: its line comes before its record.
    With(&'a str),
    /// It is about to go back: its line goes before its record.
    Without(&'a str),
}

/// Writes the forwarder's list ([`Layout::read_factories`]) whole: a line for
/// each factory whose record says HTTPS. So whatever a run that was cut off left
/// in it, the next one puts right.
///
/// A factory is at the address that its machine is pinned to and filtered at.
/// One that is not gets no line, since another machine could come to have that
/// address. Where the host does not say, the line stays as it was. No factory
/// changes another's line. What a person is to know comes back.
pub fn write_list(
    l: &Layout,
    machines: &impl Machines,
    but: But<'_>,
    now: DateTime<Utc>,
) -> Result<Vec<String>, String> {
    let _held = lock(l)?;
    let path = l.read_factories();
    let before = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) if e.kind() == ErrorKind::InvalidData => String::new(),
        Err(e) => return Err(at(&path, e)),
    };
    let records = l.read_records();
    let is_https = |name: &str| {
        let record = Record::read(&records, name, now);
        record.is_ok_and(|record| matches!(record.road(), Road::Https(_)))
    };
    let mut names: BTreeSet<String> = recorded(l)?.into_iter().filter(|n| is_https(n)).collect();
    match but {
        But::None => {}
        But::With(name) => {
            names.insert(name.to_owned());
        }
        But::Without(name) => {
            names.remove(name);
        }
    }
    let (mut text, mut said) = (String::new(), Vec::new());
    for name in &names {
        let on = Target::of(name).map_err(|e| e.to_string())?;
        let host = format!("{name}.incus ");
        match provision::address_held(machines, &on) {
            Ok(Some(address)) => text.push_str(&format!("{host}{address}:{PORT}\n")),
            Ok(None) => said.push(format!(
                "factory {name}: its machine is not held to one address, so the workshop does not \
                 reach its read port"
            )),
            Err(why) => {
                let old = before
                    .split_inclusive('\n')
                    .find(|at| at.starts_with(&host));
                text.extend(old.filter(|line| line.ends_with('\n')));
                said.push(format!(
                    "factory {name}: the address of its machine is not known, and the list of the \
                     read ports has what it had: {why}"
                ));
            }
        }
    }
    put(&path, &text)?;
    Ok(said)
}

#[cfg(test)]
mod tests;
