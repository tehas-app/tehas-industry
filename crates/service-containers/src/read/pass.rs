//! The hourly pass over the factories' reads, `industry read pass`: each factory
//! that is read over HTTPS is compared and renewed, each in a thread of its own,
//! and then the forwarder's list is written. One that is slow or silent holds up
//! no other.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use chrono::Utc;
use factory_api::factory::{ApiOutcome, Backend, Factory};
use factory_read::{
    Did, FEATURE, Fault, Host, Mark, PASS_TIME, PORT, Record, RecordError, Road, Writing, facts,
    remove_keys,
};
use provision::layout::Layout;
use provision::{Machines, Target};
use tokio::time::timeout;

use super::leave::{Stands, back};
use super::words::{line, may_pass, told};
use super::{But, ContainerKeys, files_out, over_https, person, write_list};

/// How many factories are visited at once. Each step in a machine is a process
/// of the host's, and each holds its thread.
const AT_ONCE: usize = 8;
/// The most factories that one industry is made for.
const FACTORIES: usize = 20;
/// The longest that a factory's answer on its release may take.
const SAYS: Duration = Duration::from_secs(60);
/// The longest that another writer of its record is waited for.
const WAITS: Duration = Duration::from_secs(30);

const _: () = {
    let one = PASS_TIME.as_secs() + SAYS.as_secs() + WAITS.as_secs();
    let rounds = FACTORIES.div_ceil(AT_ONCE) as u64;
    assert!(rounds * one < 60 * 60, "a pass is done before the next");
};

/// What a pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pass {
    /// What a person is to know, a line each.
    pub said: Vec<String>,
    /// What was not good and may pass by itself, a line each. The doctor has it from
    /// the notes.
    pub waits: Vec<String>,
    /// What a person has to act on, a line each with its next step.
    pub wrong: Vec<String>,
    /// How many factories were compared and found good.
    pub good: usize,
}

/// One pass over `factories`, the settings' own, on the host with the mark `mark`. Of
/// a factory whose record says MCP it takes away what a cut step left: its line in the
/// list, its keys and their files. What each visit saw is in its notes too, which the
/// doctor reads.
pub fn pass<'s, M: Machines + Sync, B: Backend + Sync>(
    l: &Layout,
    machines: &M,
    project: Option<&str>,
    backend: &B,
    mark: &Mark,
    factories: impl IntoIterator<Item = &'s settings::Factory>,
) -> Pass {
    let factories: Vec<&settings::Factory> = factories.into_iter().collect();
    let next = AtomicUsize::new(0);
    let seen = Mutex::new(vec![None; factories.len()]);
    std::thread::scope(|threads| {
        for _ in 0..AT_ONCE.min(factories.len()) {
            threads.spawn(|| {
                while let Some((n, f)) = {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    factories.get(n).map(|f| (n, f))
                } {
                    let visit = visited(l, (machines, project), backend, mark, f);
                    seen.lock().unwrap_or_else(PoisonError::into_inner)[n] = Some(visit);
                }
            });
        }
    });
    let mut pass = Pass::default();
    // In the order of the settings, whoever was done first.
    for one in seen.into_inner().unwrap_or_else(PoisonError::into_inner) {
        let one: Pass = one.unwrap_or_default();
        pass.said.extend(one.said);
        pass.waits.extend(one.waits);
        pass.wrong.extend(one.wrong);
        pass.good += one.good;
    }
    // Where none was ever read over HTTPS there is no list and no forwarder.
    if !over_https(l).is_empty() || l.read_factories().exists() {
        match write_list(l, machines, But::None, Utc::now()) {
            Ok(said) => pass.said.extend(said),
            Err(why) => pass.wrong.push(why),
        }
    }
    pass
}

/// The machines, and the project they are in for what a person is told to run.
type On<'a, M> = (&'a M, Option<&'a str>);

/// One factory, on a runtime of this thread's own: a step in a machine holds the
/// thread until it has ended.
fn visited<M: Machines + Sync, B: Backend + Sync>(
    l: &Layout,
    (machines, project): On<'_, M>,
    backend: &B,
    mark: &Mark,
    f: &settings::Factory,
) -> Pass {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    match runtime {
        Ok(runtime) => runtime.block_on(visit(l, (machines, project), backend, mark, f)),
        Err(e) => Pass {
            wrong: vec![format!("factory {}: it was not looked at: {e}", f.name)],
            ..Pass::default()
        },
    }
}

async fn visit<M: Machines + Sync, B: Backend + Sync>(
    l: &Layout,
    (machines, project): On<'_, M>,
    backend: &B,
    mark: &Mark,
    f: &settings::Factory,
) -> Pass {
    let (records, name) = (l.read_records(), f.name.as_str());
    let mut pass = Pass::default();
    match Record::read(&records, name, Utc::now()).map(|r| r.road().clone()) {
        Ok(Road::Mcp) => {
            pass.said = left_over(l, (machines, project), backend, mark, name).await;
            return pass;
        }
        Ok(Road::Https(_)) => {}
        // One that shares a pin or a key is told by the pass itself, which clears
        // what it can.
        Err(RecordError::Shared { .. }) => {}
        Err(e) => {
            pass.wrong.push(told(&records, name, &Fault::Record(e)));
            return pass;
        }
    }
    // A move to a release without the interface that was cut off is ended here:
    // the factory's own word is what leads its reads back.
    let api = timeout(SAYS, Factory::new(backend, name).api_outcome()).await;
    if matches!(api, Ok(ApiOutcome::Named(api)) if !api.has(FEATURE)) {
        match back(l, machines, project, backend, name).await {
            Ok(said) => pass.said.extend(said),
            Err(Stands::ForNow(why)) => {
                pass.waits.push(line(
                    name,
                    &format!("it has no read interface any more: {why}"),
                    "none now, the next hourly pass goes on",
                ));
                return stopped_or_not(l, name, pass);
            }
            // The step is the first line's, and the rest is of key files that are left.
            Err(Stands::ForAPerson(lines)) => {
                let mut lines = lines.into_iter();
                pass.wrong.extend(lines.next());
                pass.said.extend(lines);
            }
        }
        return pass;
    }
    let on = match Target::of(name) {
        Ok(on) => on,
        Err(_) => return pass,
    };
    // Without an address of its own the record's would be the forwarder's, which
    // takes nothing from the host.
    let at = match provision::address_held(machines, &on) {
        Ok(Some(at)) => at,
        Ok(None) => {
            pass.wrong.push(line(
                name,
                "its machine is not held to one address, so its reads are not looked at",
                &super::words::anew(name),
            ));
            return pass;
        }
        Err(why) => {
            pass.waits.push(line(
                name,
                &format!("the host does not say the address of its machine: {why}"),
                "none now, the next hourly pass asks again",
            ));
            return stopped_or_not(l, name, pass);
        }
    };
    let keys = ContainerKeys(machines);
    let host = Host::new(&records, backend, &keys, mark.clone());
    let passed = host.pass(&person::asked(name, f, (at, PORT).into())).await;
    for did in passed.did.iter().filter(|did| **did != Did::Compared) {
        pass.said.push(format!("factory {name}: {did}"));
    }
    for fault in &passed.faults {
        let to = match may_pass(fault) {
            true => &mut pass.waits,
            false => &mut pass.wrong,
        };
        to.push(told(&records, name, fault));
    }
    if passed.faults.is_empty() {
        pass.good = 1;
    }
    stopped_or_not(l, name, pass)
}

/// What may pass by itself wants a person all the same once the factory's readers
/// have stopped: its record trusts no certificate, or agreed with it too long ago.
fn stopped_or_not(l: &Layout, name: &str, mut pass: Pass) -> Pass {
    let facts = facts(&l.read_records(), name);
    let has_pin = matches!(&facts.road, Ok(Road::Https(road)) if road.pin.is_some());
    if !has_pin || facts.is_compared != Some(true) {
        pass.wrong.append(&mut pass.waits);
    }
    pass
}

/// The keys of a factory that is read by MCP are of a first step to HTTPS, or of a way
/// back, that was cut off: they go at the factory, and then their files. A person's
/// command that is at work has the record, and is left alone.
async fn left_over<M: Machines + Sync, B: Backend + Sync>(
    l: &Layout,
    (machines, project): On<'_, M>,
    backend: &B,
    mark: &Mark,
    name: &str,
) -> Vec<String> {
    let records = l.read_records();
    let has_files = ContainerKeys(machines).has_any(name);
    if !has_files && !Record::has_first_step(&records, name) {
        return Vec::new();
    }
    let Ok(held) = Writing::take_now(&records, name) else {
        return Vec::new();
    };
    if !matches!(
        held.record(Utc::now()).map(|r| r.road().clone()),
        Ok(Road::Mcp)
    ) {
        return Vec::new();
    }
    let may_land = Record::may_land(&records, name, Utc::now());
    let there = remove_keys(backend, &[name.to_owned()], mark).await;
    let mut said = Vec::new();
    // How a command ended says nothing of the keys: a machine that is off ends it too.
    // Only a removal that went well settles them, a release without the interface, or
    // the time by which each has ended.
    let is_settled = match there.first() {
        None => !may_land,
        Some((_, why)) => {
            let api = timeout(SAYS, Factory::new(backend, name).api_outcome()).await;
            let is_without = matches!(api, Ok(ApiOutcome::Named(api)) if !api.has(FEATURE));
            let is_outlived = Record::has_outlived_keys(&records, name, Utc::now());
            let then = match is_without {
                true => "The release that it runs has no read interface, so none is good there now",
                false => "The next hourly pass asks it again",
            };
            said.push(format!(
                "factory {name}: its keys to the read port may be left there: {why}. {then}, and \
                 each ends by itself within 90 days"
            ));
            is_without || is_outlived
        }
    };
    // The files go whatever the factory says. The word is there before they do, or
    // nothing names keys that are left.
    if !is_settled
        && !Record::has_first_step(&records, name)
        && let Err(why) = Record::first_step(&held)
    {
        said.push(format!("factory {name}: {why}"));
        return said;
    }
    let left = files_out(machines, project, &[(name.to_owned(), true)], Instant::now);
    if left.is_empty() && is_settled {
        Record::first_step_ended(&held);
    }
    if left.is_empty() && has_files {
        said.push(format!(
            "factory {name}: the files with keys that were left in the workshop's container are \
             removed"
        ));
    }
    said.extend(left);
    said
}
