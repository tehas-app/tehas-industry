//! The two ways back from HTTPS: a factory that moved to a release without the
//! interface, and industry itself. Each can be cut off anywhere and be run
//! again. No failed read leads here.

use std::fs;
use std::io::ErrorKind;
use std::net::IpAddr;

use chrono::Utc;
use factory_api::factory::{ApiOutcome, Backend, Factory};
use factory_read::{FEATURE, Features, Mark, Record, RecordError, Writing, remove_keys};
use provision::Machines;
use provision::create::{Runner, Step, run_steps};
use provision::layout::{Layout, READ_FORWARD, READ_FORWARD_PORT, READ_PASS};

use super::{But, ContainerKeys, at, is_https, no_keys, recorded, step, write_list};
use crate::fence;

/// After the move of `factory` to a release without the interface, done or not.
/// Its reads go by MCP again once its own answer says that the interface is
/// gone, and not before: until then they stop. What a person is to know comes
/// back.
pub async fn moved_back<B: Backend>(
    l: &Layout,
    machines: &(impl Machines + Sync),
    backend: &B,
    factory: &str,
) -> Result<Vec<String>, String> {
    let features = match Factory::new(backend, factory).api_outcome().await {
        ApiOutcome::Named(api) if api.has(FEATURE) => Features::With,
        ApiOutcome::Named(_) => Features::Without,
        ApiOutcome::Silent(_) | ApiOutcome::Broken(_) => Features::Unread,
    };
    let mut said = Vec::new();
    match features {
        Features::Without => {
            let held = Writing::take(&l.read_records(), factory).await;
            let held = held.map_err(|e| e.to_string())?;
            match Record::back_to_mcp(&held, features, Utc::now()) {
                Ok(()) => said.push(format!("{factory} is read by MCP again")),
                Err(RecordError::Unchanged) => {}
                Err(e) => return Err(e.to_string()),
            }
            said.extend(no_keys(&ContainerKeys(machines), factory).await);
        }
        Features::With => said.push(format!(
            "{factory} has not moved, and is read over HTTPS as before once its read server runs. \
             It may be switched off: run the upgrade again, or, as the factory's user, systemctl \
             --user enable --now {}",
            settings::READ_UNIT
        )),
        Features::Unread => said.push(format!(
            "{factory} does not say which release it runs, so its reads stay stopped. The next \
             hourly pass asks it again"
        )),
    }
    // Without its line while nothing is known of it.
    let but = match features {
        Features::Unread => But::Without(factory),
        _ => But::None,
    };
    said.extend(write_list(l, machines, but, Utc::now())?);
    Ok(said)
}

/// The factories whose records say HTTPS.
pub fn over_https(l: &Layout) -> Vec<String> {
    let mut names = recorded(l).unwrap_or_default();
    names.retain(|name| is_https(l, name));
    names
}

/// Whether [`leave`] has anything to do on this host.
pub fn is_here(l: &Layout) -> bool {
    l.read_records().exists() || l.units().join(READ_FORWARD).exists()
}

/// Takes the read interface out of the host, before a release of industry that
/// does not know it is put in place, and says what it does. The readers of now
/// read on throughout: each record says MCP before anything else goes. Then the
/// keys, the forwarder, its port in the fence, and the list.
///
/// A factory that does not answer holds nothing up: its keys were in the
/// container alone, and they are gone from there. A record that is damaged is
/// left as it is; its factory's reads stand still with this release, and the
/// other one does not look at it. `workshop` is the bridge's address where there
/// is a workshop, whose fence has the port.
pub async fn leave<R: Runner, B: Backend>(
    r: &R,
    machines: &(impl Machines + Sync),
    l: &Layout,
    workshop: Option<IpAddr>,
    backend: &B,
    mark: Option<&Mark>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    // First, so that no pass renews what goes.
    for unit in READ_PASS {
        unit_away(r, l, unit, say)?;
    }
    let names = recorded(l)?;
    for name in &names {
        let held = match Writing::take(&l.read_records(), name).await {
            Ok(held) => held,
            Err(e) => return Err(format!("factory {name}: {e}. Run this again")),
        };
        match Record::leave(&held, Utc::now()) {
            Ok(true) => say(&format!(
                "factory {name}: read by MCP again, until a person says yes to HTTPS once more"
            )),
            Ok(false) => {}
            Err(RecordError::NotWritten) => {
                return Err(format!(
                    "factory {name}: its record could not be written. Run this again"
                ));
            }
            Err(e) => say(&format!("factory {name}: {e}. It is left as it is")),
        }
    }
    let keys = ContainerKeys(machines);
    for name in &names {
        // The files last: while one is there the next run asks the factory too.
        if let Some(mark) = mark
            && super::has_keys(&keys, name).await
            && let Err(why) = remove_keys(backend, name, mark).await
        {
            say(&format!(
                "factory {name}: its keys to the read port were not removed there: {why}. \
                 Nobody has them any more, and they end by themselves"
            ));
        }
        no_keys(&keys, name).await.iter().for_each(|line| say(line));
    }
    unit_away(r, l, READ_FORWARD, say)?;
    if let Some(bridge) = workshop {
        fence::shut(r, READ_FORWARD_PORT, bridge, say)?;
    }
    let list = l.read_factories();
    match fs::remove_file(&list) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(at(&list, e)),
        _ => Ok(()),
    }
}

/// Stops and disables the host's unit `unit` and removes its file. The file
/// goes last, so a run that was cut off does it again.
fn unit_away<R: Runner>(
    r: &R,
    l: &Layout,
    unit: &'static str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let file = l.units().join(unit);
    if !file.exists() {
        return Ok(());
    }
    let off = argv_owners::systemd_argv("disable", &["--now"], unit);
    run_steps(r, &[step(&format!("stop {unit} for good"), &off)], say)?;
    fs::remove_file(&file).map_err(|e| at(&file, e))?;
    let read = argv_owners::systemd_argv_no_unit("daemon-reload", &[]);
    let steps: [Step; 1] = [step("systemd: read the units", &read)];
    run_steps(r, &steps, say)
}
