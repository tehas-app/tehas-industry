//! The hourly pass over the factories' reads, `industry read pass`: each factory
//! that is read over HTTPS is compared and renewed, each in a thread of its own,
//! and then the forwarder's list is written. One that is slow or silent holds up
//! no other.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use chrono::Utc;
use factory_api::factory::{ApiOutcome, Backend, Factory};
use factory_read::{Did, FEATURE, Fault, Host, Mark, PASS_TIME, PORT, Record, RecordError, Road};
use provision::layout::Layout;
use provision::{Machines, Target};
use tokio::time::timeout;

use super::words::{line, told};
use super::{But, ContainerKeys, moved_back, over_https, person, write_list};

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
    /// What is wrong, a line each with its next step.
    pub wrong: Vec<String>,
    /// How many factories were compared and found good.
    pub good: usize,
}

/// One pass over `factories`, the settings' own, on the host with the mark
/// `mark`. A factory whose record says MCP is left alone. What each visit saw is
/// in its notes too, which the doctor reads.
pub fn pass<'s, M: Machines + Sync, B: Backend + Sync>(
    l: &Layout,
    machines: &M,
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
                    let visit = visited(l, machines, backend, mark, f);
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

/// One factory, on a runtime of this thread's own: a step in a machine holds the
/// thread until it has ended.
fn visited<M: Machines + Sync, B: Backend + Sync>(
    l: &Layout,
    machines: &M,
    backend: &B,
    mark: &Mark,
    f: &settings::Factory,
) -> Pass {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    match runtime {
        Ok(runtime) => runtime.block_on(visit(l, machines, backend, mark, f)),
        Err(e) => Pass {
            wrong: vec![format!("factory {}: it was not looked at: {e}", f.name)],
            ..Pass::default()
        },
    }
}

async fn visit<M: Machines + Sync, B: Backend + Sync>(
    l: &Layout,
    machines: &M,
    backend: &B,
    mark: &Mark,
    f: &settings::Factory,
) -> Pass {
    let (records, name) = (l.read_records(), f.name.as_str());
    let mut pass = Pass::default();
    match Record::read(&records, name, Utc::now()).map(|r| r.road().clone()) {
        Ok(Road::Mcp) => return pass,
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
        match moved_back(l, machines, backend, name).await {
            Ok(said) => pass.said.extend(said),
            Err(why) => pass.wrong.push(line(
                name,
                &format!("it has no read interface any more: {why}"),
                "none now, the next hourly pass goes on",
            )),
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
            pass.wrong.push(line(
                name,
                &format!("the host does not say the address of its machine: {why}"),
                "none now, the next hourly pass asks again",
            ));
            return pass;
        }
    };
    let keys = ContainerKeys(machines);
    let host = Host::new(&records, backend, &keys, mark.clone());
    let passed = host.pass(&person::asked(name, f, (at, PORT).into())).await;
    for did in passed.did.iter().filter(|did| **did != Did::Compared) {
        pass.said.push(format!("factory {name}: {did}"));
    }
    let wrong = passed.faults.iter().map(|e| told(&records, name, e));
    pass.wrong.extend(wrong);
    if pass.wrong.is_empty() {
        pass.good = 1;
    }
    pass
}
