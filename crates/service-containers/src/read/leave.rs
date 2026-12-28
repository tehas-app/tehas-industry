//! The two ways back from HTTPS: a factory that moved to a release without the
//! interface, and industry itself. Each can be cut off anywhere and be run
//! again. No failed read leads here.

use std::fs;
use std::io::ErrorKind;
use std::time::Instant;

use chrono::Utc;
use factory_api::factory::{ApiOutcome, Backend, Factory};
use factory_read::{FEATURE, Features, Mark, REMOVALS, Record, RecordError, Writing, remove_keys};
use provision::create::{Runner, Step, run_steps};
use provision::layout::{Layout, READ_FORWARD, READ_FORWARD_PORT, READ_PASS};
use provision::{Machines, STEP_BOUND};

use super::{But, at, files, is_https, known, listed, recorded, step, write_list};
use crate::fence;

/// After the move of `factory` to a release without the interface, done or not.
/// Its reads go by MCP again once its own answer says that the interface is
/// gone, and not before: until then they stop. What a person is to know comes
/// back. `project` is that of `machines`, for what a person is told to run.
pub async fn moved_back<B: Backend>(
    l: &Layout,
    machines: &(impl Machines + Sync),
    project: Option<&str>,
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
            let held = held.map_err(|e| {
                format!(
                    "{factory} has moved, and its reads stand still: {e}. Run the same command \
                     again, which leads them to MCP and moves nothing"
                )
            })?;
            match Record::back_to_mcp(&held, features, Utc::now()) {
                Ok(()) => said.push(format!("{factory} is read by MCP again")),
                Err(RecordError::Unchanged) => {}
                Err(RecordError::NotWritten) => return Err(RecordError::NotWritten.to_string()),
                Err(e) => said.push(format!(
                    "{factory} has moved, and its reads stay stopped: {e}. It is not led to MCP by \
                     a record that is not sound. sudo industry doctor says what to do"
                )),
            }
            let left = [(factory.to_owned(), true)];
            said.extend(files::files_out(machines, project, &left, Instant::now));
        }
        Features::With => said.push(format!(
            "{factory} has not moved, and is read over HTTPS as before once its read server runs. \
             It may be switched off: run the upgrade again, or, as the factory's user, systemctl \
             --user enable --now {}",
            factory_read::UNIT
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

/// The factories that a way back of industry led to MCP, by this run or an
/// earlier one, and that nobody has said yes to HTTPS for since.
pub fn led_back(l: &Layout) -> Vec<String> {
    let mut names = recorded(l).unwrap_or_default();
    names.retain(|name| Record::was_led_back(&l.read_records(), name, Utc::now()));
    names
}

/// Whether [`leave`] has anything to do on this host.
pub fn is_here(l: &Layout) -> bool {
    l.read_records().exists() || l.units().join(READ_FORWARD).exists()
}

/// Both parts of [`leave`] that go by the number of the factories, and what a
/// factory's users can hold up of them. An upgrade ends the whole after
/// [`STEP_BOUND`], so they have less than two thirds of that.
const _: () = assert!((REMOVALS.as_secs() + files::FILES.as_secs()) * 3 < STEP_BOUND.as_secs() * 2);

/// Takes the read interface out of the host, before a release of industry that
/// does not know it is put in place, and says what it does. The readers of now
/// read on throughout: each record says MCP before anything else goes. Then the
/// keys, the forwarder, its port in the fence, and the list.
///
/// It goes by all that names a factory: those that ever had a record, the
/// records, the list and the key files in the container. One that does not
/// answer, or not in time, holds nothing up: it is named, and no reader uses its
/// keys any more. A record that is damaged is left as it is; its factory's reads
/// stand still with this release, and the other one does not look at it.
/// Where the settings have a workshop, its fence has the port.
pub async fn leave<R: Runner, B: Backend>(
    r: &R,
    machines: &(impl Machines + Sync),
    l: &Layout,
    has_workshop: bool,
    backend: &B,
    mark: Option<&Mark>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    // First, so that no pass renews what goes.
    for unit in READ_PASS {
        unit_away(r, l, unit, say)?;
    }
    let known = known(l).unwrap_or_else(|why| {
        say(&format!(
            "{why}. The factories are taken from their records"
        ));
        None
    });
    let known = known.unwrap_or_default();
    let records = l.read_records();
    let recorded = recorded(l)?;
    // Before a record says MCP: which of them may have a key.
    let may_have = |name: &str| Record::may_have_keys(&records, name, Utc::now());
    let looked = files::owners(machines);
    let is_known = looked.is_some();
    let placed = looked.unwrap_or_default();
    let mut names = known.clone();
    names.extend(listed(l));
    names.extend(recorded.iter().cloned());
    names.extend(placed.iter().cloned());
    let left: Vec<files::Left> = names
        .into_iter()
        .map(|n| (n.clone(), may_have(&n)))
        .collect();

    for name in known.iter().filter(|name| !recorded.contains(name)) {
        say(&format!(
            "factory {name}: the record of how it is read was lost. Its keys are looked for all \
             the same"
        ));
    }
    for name in &recorded {
        let held = match Writing::take(&records, name).await {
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

    // The files last: while one is there the next run asks the factory too.
    let asked = left
        .iter()
        .filter(|(name, may_have)| *may_have || placed.contains(name));
    let asked: Vec<String> = asked.map(|(name, _)| name.clone()).collect();
    match mark {
        _ if asked.is_empty() => {}
        Some(mark) => {
            for (name, why) in remove_keys(backend, &asked, mark).await {
                say(&format!(
                    "factory {name}: its keys to the read port may be left there: {why}. {}",
                    ended_there(&mark.names())
                ));
            }
        }
        None => say(&format!(
            "{}: this host has no machine id, by which it knows its keys at a factory, so those \
             to the read ports are left there. {}. Those of a second host begin so too",
            asked.join(", "),
            ended_there("industry-")
        )),
    }
    let never = left.iter().filter(|(_, may_have)| !may_have);
    let never: Vec<&str> = never.map(|(name, _)| name.as_str()).collect();
    if !is_known && !never.is_empty() {
        // The host knows of no key of theirs. The container could name one all
        // the same, where the host's own files were lost or put back.
        let own = mark.map_or("industry-".to_owned(), Mark::names);
        say(&format!(
            "{}: not read over HTTPS as far as this host knows, so they were not asked for keys. \
             The workshop's container does not say whose keys it has. If one of them has a key of \
             this host's: {}",
            never.join(", "),
            ended_there(&own)
        ));
    }
    let files = files::files_out(machines, r.project(), &left, Instant::now);
    files.iter().for_each(|line| say(line));
    unit_away(r, l, READ_FORWARD, say)?;
    if has_workshop {
        fence::shut(r, READ_FORWARD_PORT, say);
    }
    let list = l.read_factories();
    match fs::remove_file(&list) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(at(&list, e)),
        _ => {}
    }
    say(&format!(
        "left on this host, with no key in it: {} and {}, by which a later release knows its \
         factories, and the workshop's container is shown the first",
        records.display(),
        l.read_known().display()
    ));
    Ok(())
}

/// How a person ends the keys that stay at a factory, whose names begin with
/// `names`.
fn ended_there(names: &str) -> String {
    format!(
        "No reader uses them any more, and each ends by itself within 90 days. To end them now, \
         as the factory's user: tehas read-key list, then tehas read-key remove ID for each whose \
         name begins with {names}"
    )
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
