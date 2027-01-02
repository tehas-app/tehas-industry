//! `industry factory adopt`: move a standalone tehas factory into the
//! machine `create` made for it. The source's state is packed by `tehas
//! state pack` over ssh and unpacked by `tehas state unpack` as the factory's
//! user. Every check on either side is theirs; industry reaches the factory
//! only by running commands (AGENTS.md rule 1). The timers and paths stay
//! stopped until `create` starts them.
//!
//! What a move leaves behind it takes care of too: the units the source had
//! enabled are enabled here, the tools are brought level with the clones
//! that came over, the docs server is recreated on the new `live/`, and the
//! store is compared with the source's by `tehas state check --json` on each
//! side.

use std::collections::BTreeMap;

use factory_api::factory::quote;
use factory_api::store::{StoreCheck, store_check_args};

use crate::bounds::{BOOTSTRAP_BOUND, INSTALL_BOUND};
use crate::create::{
    CLEAN_TIMER, Ids, Machine, Runner, Step, as_user, as_user_fed, as_user_line, ids, run_steps,
    tehas_cmd,
};
use crate::cycles;

/// Whether `from` is `user@host`, with nothing in either that ssh or a shell
/// could read as more: letters, digits, `.`, `_` and `-`, and not a leading
/// `-`.
pub fn valid_source(from: &str) -> bool {
    let Some((user, host)) = from.split_once('@') else {
        return false;
    };
    let part = |s: &str| {
        !s.is_empty()
            && !s.starts_with('-')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    part(user) && part(host)
}

/// The units tehas's own procedure stops before a restore. No glob matches
/// a `.service`, so a running cycle (`tehas-cycle@N.service`) stays up and
/// `unpack` refuses with its name.
pub const STOPPED: [&str; 3] = ["tehas-*.timer", "tehas-*.path", "tehas-mcp.service"];

/// Stop the factory's timers and paths, then pipe the source's state into
/// the machine. Nothing starts or enables a unit.
pub fn adopt_steps(
    m: &Machine<'_>,
    ids: Ids,
    from: &str,
    rehearse: bool,
    project: Option<&str>,
) -> Result<Vec<Step>, String> {
    let home = m.home();
    let stop = as_user(
        m,
        ids,
        &home,
        "stop the factory's timers and paths",
        &argv_owners::systemd_user_argv("stop", &[], &STOPPED),
    )?;
    let pack = on_source_line(&factory_api::factory::state_pack_args(rehearse));
    let feed = format!("ssh -o BatchMode=yes -- {} {}", quote(from), quote(&pack));
    let unpack = as_user_fed(
        m,
        ids,
        &home,
        &feed,
        &tehas_cmd(&factory_api::factory::state_unpack_args(rehearse)),
        project,
    )?;
    let what = if rehearse {
        format!("rehearse moving the state of {from}")
    } else {
        format!("move the state of {from}")
    };
    // The move carries a factory's whole state, its history among it, from
    // another host over ssh, and unpacks it: as long as an install may take
    // ([`INSTALL_BOUND`]), past the bound on a run, since a big state on a
    // slow link outlasts that. Less is not known to be enough.
    let pipe = Step::new(&what, unpack.program, unpack.args)
        .within(INSTALL_BOUND)?
        .last_line();
    Ok(vec![stop, pipe])
}

/// `create` decides this unit from `[workshop]`, with the key it holds.
const MCP_UNIT: &str = "tehas-mcp.service";

/// The units `systemctl --user list-unit-files --plain --no-legend` names.
/// Refuses a list with anything but a `tehas-` timer, path or service: the
/// names go on a command line here, from another machine.
pub fn enabled_units(listing: &str) -> Result<Vec<String>, String> {
    let units: Vec<String> = listing
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_owned)
        .collect();
    for unit in &units {
        let name = [".timer", ".path", ".service"]
            .iter()
            .find_map(|end| unit.strip_suffix(end))
            .and_then(|u| u.strip_prefix("tehas-"));
        let good = name.is_some_and(|n| {
            !n.is_empty()
                && n.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        });
        if !good {
            return Err(format!("the source lists a unit {unit:?}"));
        }
    }
    if units.is_empty() {
        return Err("the source has no enabled tehas unit".to_owned());
    }
    Ok(units)
}

fn store(side: &str, answer: &str) -> Result<StoreCheck, String> {
    let shown = factory_api::factory::shown(&store_check_args());
    StoreCheck::parse(answer.trim())
        .map_err(|e| format!("{shown} on {side} answered no report: {e}"))
}

/// One line on the store that arrived, against the source's when there is
/// one to hold it to. A rehearsal has none: its source is running.
pub fn store_report(source: Option<&str>, machine: &str) -> Result<String, String> {
    let here = store("the machine", machine)?;
    let total: u64 = here.rows.values().sum();
    let line = format!(
        "the store: integrity ok, schema {}, {total} rows in {} tables",
        here.schema,
        here.rows.len()
    );
    let Some(source) = source else {
        return Ok(line);
    };
    let there = store("the source", source)?;
    if there.schema != here.schema {
        return Err(format!(
            "the store: schema {} on the source, {} here",
            there.schema, here.schema
        ));
    }
    let tables: std::collections::BTreeSet<&String> =
        there.rows.keys().chain(here.rows.keys()).collect();
    let differ: Vec<String> = tables
        .into_iter()
        .filter(|t| there.rows.get(*t) != here.rows.get(*t))
        .map(|t| {
            let count = |rows: &BTreeMap<String, u64>| rows.get(t).copied().unwrap_or(0);
            format!(
                "{} {} here {}",
                bounded::word(t),
                count(&there.rows),
                count(&here.rows)
            )
        })
        .collect();
    if !differ.is_empty() {
        return Err(format!(
            "the store differs from the source's (source, here): {}",
            differ.join(", ")
        ));
    }
    Ok(format!("{line}, the same as the source"))
}

/// What a real move needs once the state is here. `tree` is the tehas tree
/// on the machine, where `bootstrap.sh` is. No unit starts: `enable` alone,
/// so `create` still starts them. The router is `create`'s too, once the
/// last settings are pushed, since the address it binds comes from them.
pub fn after_steps(
    m: &Machine<'_>,
    ids: Ids,
    tree: &str,
    units: &[String],
) -> Result<Vec<Step>, String> {
    let home = m.home();
    let docs = format!(
        ". {home}/tehas/env.sh && \
         docker compose -f {home}/tehas/edge/docs.compose.yaml up -d --force-recreate"
    );
    // A source nobody enabled the cleaner on had no store backup; here it
    // gets one.
    let cleaner = (!units.iter().any(|u| u == CLEAN_TIMER)).then_some(CLEAN_TIMER);
    let enabled: Vec<&str> = units.iter().map(String::as_str).chain(cleaner).collect();
    let enable = argv_owners::systemd_user_argv("enable", &[], &enabled);
    Ok(vec![
        // The clone of pi-rukas came over; what is built from it did not.
        as_user(
            m,
            ids,
            tree,
            "bring the tools level with the clones (bootstrap.sh user)",
            &["./bootstrap.sh", "user"],
        )?
        .within(BOOTSTRAP_BOUND)?,
        // live/ is a bind mount, and unpack put another directory there
        // (tehas host/docs/api.md, "tehas state").
        as_user(
            m,
            ids,
            &home,
            "recreate the docs server on the new live/",
            &["bash", "-c", &docs],
        )?,
        as_user(m, ids, &home, "enable the units the source had", &enable)?,
    ])
}

/// Ask the source something: it is read over ssh, as the pack is.
fn on_source<R: Runner>(runner: &R, from: &str, what: &str, cmd: &str) -> Result<String, String> {
    let args: Vec<String> = ["-o", "BatchMode=yes", "--", from, cmd]
        .map(str::to_owned)
        .to_vec();
    let out = runner
        .ask("ssh", &args)
        .map_err(|e| format!("{what}: {e}"))?;
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// A `tehas` command as a shell line for the source's login, `args` from
/// factory-api's builders: the pack, and the store check every tehas from
/// 1.0 has. The source is a standalone tehas host, which industry does not
/// run, so no `Backend` of industry's reaches it.
fn on_source_line(args: &[String]) -> String {
    format!(". ~/tehas/env.sh && ~/tehas/bin/tehas {}", args.join(" "))
}

/// Move `from`'s state into `m`, then what the move leaves behind: `tree` is
/// the tehas tree on the machine. Refuses a machine whose tehas industry does
/// not manage, which lacks `state-move` among others, before anything is
/// stopped or copied, and a source whose
/// units cannot be read too. While the machine names a cycle that runs it is
/// refused as well, asked before its timers stop and again before its state goes.
pub fn adopt<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    tree: &str,
    from: &str,
    rehearse: bool,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let ids = ids(runner, m)
        .map_err(|e| format!("no running machine (run industry factory create first): {e}"))?;
    let api = factory_api::factory::api_args();
    let probe = m.user_run(ids, &m.home(), &tehas_cmd(&api))?;
    let out = m.ask_in(runner, "tehas api", &probe)?;
    let api = factory_api::Api::read("tehas api", &out)?;
    // `state-move` is in NEEDED, so a machine industry manages has it.
    api.check_manageable().map_err(|e| {
        format!("not managed: {e}; move the machine to a release industry manages first")
    })?;
    // The store is compared through the API alone, so a machine whose tehas
    // cannot answer is refused before anything stops.
    if !api.has(factory_api::STORE_CHECK) {
        return Err(format!(
            "the machine's tehas lacks {:?}; move the machine to a release industry manages first",
            factory_api::STORE_CHECK
        ));
    }
    // A rehearsal is rebuilt, so it enables nothing and owes nothing.
    let units = if rehearse {
        Vec::new()
    } else {
        enabled_units(&on_source(
            runner,
            from,
            "the source's enabled units",
            ". ~/tehas/env.sh && systemctl --user list-unit-files --state=enabled \
             --plain --no-legend 'tehas-*'",
        )?)?
    };
    let project = runner.project();
    let steps = adopt_steps(m, ids, from, rehearse, project)?;
    let (stop, unpack) = steps.split_at(1);
    let none_run = || cycles::none_run(runner, m.name);
    none_run().map_err(|e| format!("{e}; nothing was changed"))?;
    run_steps(runner, stop, say)?;
    // Until its timers had stopped the factory could start one.
    none_run().map_err(|e| {
        format!(
            "{e}; the factory's state is as it was, but its timers and paths are stopped (sudo \
             industry factory create {} starts them again)",
            m.name
        )
    })?;
    run_steps(runner, unpack, say)?;

    let home = m.home();
    let check = as_user_line(m, ids, &home, &tehas_cmd(&store_check_args()), project)?;
    let moved = "the state is on the machine";
    let shown = factory_api::factory::shown(&store_check_args());
    // A store that fails its check prints no object and exits 1, its words
    // on standard error. Asked of the runner, as before the API had the
    // command: through the port Incus's own refusal is a fault, and that
    // reading changes the words. Its home is IND-G1 slice 13.
    let here = runner
        .ask(check.program, &check.args)
        .map_err(|e| format!("{moved}, but {shown} on the machine: {e}"))?;
    if !here.ok() {
        return Err(format!(
            "{moved}, but {shown} on the machine: {}",
            here.failure()
        ));
    }
    let here = String::from_utf8_lossy(&here.stdout);
    let source = if rehearse {
        None
    } else {
        Some(
            on_source(
                runner,
                from,
                &format!("{shown} on the source"),
                &on_source_line(&store_check_args()),
            )
            .map_err(|e| format!("{moved}, but {e}"))?,
        )
    };
    let line = store_report(source.as_deref(), &here).map_err(|e| format!("{moved}, but {e}"))?;
    say(&line);
    if rehearse {
        return Ok(());
    }
    let (mcp, units): (Vec<String>, Vec<String>) = units.into_iter().partition(|u| u == MCP_UNIT);
    if !mcp.is_empty() {
        say(&format!(
            "the source had {MCP_UNIT} enabled; here [workshop] decides it, with its keys"
        ));
    }
    run_steps(runner, &after_steps(m, ids, tree, &units)?, say)
}
