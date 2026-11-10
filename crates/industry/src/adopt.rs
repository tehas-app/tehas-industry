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
//! store is compared with the source's.

use std::collections::BTreeMap;

use crate::backend::{Backend, Output};
use crate::create::{CLEAN_TIMER, Ids, Machine, Runner, Step, as_user, ids, quote, run_steps};

/// The feature `tehas api --json` lists on a release that has `state pack`
/// and `state unpack`.
pub use factory_api::STATE_MOVE as FEATURE;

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
pub const STOPPED: [&str; 4] = [
    "tehas-*.timer",
    "tehas-*.path",
    "tehas-energy.service",
    "tehas-mcp.service",
];

/// Stop the factory's timers and paths, then pipe the source's state into
/// the machine. Nothing starts or enables a unit.
pub fn adopt_steps(m: &Machine<'_>, ids: Ids, from: &str, rehearse: bool) -> Vec<Step> {
    let home = m.home();
    let stop = as_user(
        m,
        ids,
        &home,
        "stop the factory's timers and paths",
        &[&["systemctl", "--user", "stop"], &STOPPED[..]].concat(),
    );
    // unpack refuses a rehearsal archive unless it gets the flag too.
    let mut unpack_args = vec!["tehas", "state", "unpack"];
    if rehearse {
        unpack_args.push("--rehearse");
    }
    unpack_args.push("-");
    let unpack = as_user(m, ids, &home, "", &unpack_args);
    let mut pack = String::from(". ~/tehas/env.sh && ~/tehas/bin/tehas state pack");
    if rehearse {
        pack.push_str(" --rehearse");
    }
    pack.push_str(" -");
    let target: Vec<String> = unpack.args.iter().map(|a| quote(a)).collect();
    let script = format!(
        "set -o pipefail; ssh -o BatchMode=yes -- {} {} | {} {}",
        quote(from),
        quote(&pack),
        unpack.program,
        target.join(" ")
    );
    let what = if rehearse {
        format!("rehearse moving the state of {from}")
    } else {
        format!("move the state of {from}")
    };
    let mut pipe = Step::new(&what, "bash", vec!["-c".to_owned(), script]);
    pipe.last_error = true;
    vec![stop, pipe]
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

/// What `store check` answers (tehas `console/store`).
#[derive(serde::Deserialize)]
struct Store {
    integrity: String,
    schema: i64,
    rows: BTreeMap<String, i64>,
}

fn store(side: &str, answer: &str) -> Result<Store, String> {
    let s: Store = serde_json::from_str(answer.trim())
        .map_err(|e| format!("store check on {side} answered no report: {e}"))?;
    if s.integrity != "ok" {
        return Err(format!("the store on {side}: {}", s.integrity));
    }
    Ok(s)
}

/// One line on the store that arrived, against the source's when there is
/// one to hold it to. A rehearsal has none: its source is running.
pub fn store_report(source: Option<&str>, machine: &str) -> Result<String, String> {
    let here = store("the machine", machine)?;
    let total: i64 = here.rows.values().sum();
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
            let count = |rows: &BTreeMap<String, i64>| rows.get(t).copied().unwrap_or(0);
            format!("{t} {} here {}", count(&there.rows), count(&here.rows))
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
pub fn after_steps(m: &Machine<'_>, ids: Ids, tree: &str, units: &[String]) -> Vec<Step> {
    let home = m.home();
    let docs = format!(
        ". {home}/tehas/env.sh && \
         docker compose -f {home}/tehas/edge/docs.compose.yaml up -d --force-recreate"
    );
    // A source nobody enabled the cleaner on had no store backup; here it
    // gets one.
    let cleaner = (!units.iter().any(|u| u == CLEAN_TIMER)).then_some(CLEAN_TIMER);
    let enable: Vec<&str> = ["systemctl", "--user", "enable"]
        .into_iter()
        .chain(units.iter().map(String::as_str))
        .chain(cleaner)
        .collect();
    vec![
        // The clone of pi-rukas came over; what is built from it did not.
        as_user(
            m,
            ids,
            tree,
            "bring the tools level with the clones (bootstrap.sh user)",
            &["./bootstrap.sh", "user"],
        ),
        // live/ is a bind mount, and unpack put another directory there
        // (tehas host/docs/api.md, "tehas state").
        as_user(
            m,
            ids,
            &home,
            "recreate the docs server on the new live/",
            &["bash", "-c", &docs],
        ),
        as_user(m, ids, &home, "enable the units the source had", &enable),
    ]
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

/// The store's check, as tehas's restore steps run it (host/docs/operating.md).
/// tehas#1185 asks for a command of the API in its place.
const STORE_CHECK: &str = "TEHAS_HOME=$HOME/tehas $HOME/tehas/libexec/store check";

/// The factory API's own answer to `store check` (tehas host/docs/api.md,
/// "tehas state check", feature `state-check`), run through the backend as
/// the factory's user. It reports the state store's schema, never the
/// analytics copy's.
pub const STATE_CHECK: [&str; 3] = ["state", "check", "--json"];

/// The state store's schema version in a `store check` answer, or why the
/// answer holds none. It is read by the same parser `store_report` uses, so
/// the two never disagree; a negative number is no version either.
pub fn schema_of(answer: &str) -> Result<i64, String> {
    let s = store("the factory", answer)?;
    if s.schema < 0 {
        return Err(format!(
            "store check on the factory answered schema {}, which is no version",
            s.schema
        ));
    }
    Ok(s.schema)
}

/// What `tehas state check --json` gave back: an error when the factory
/// refused to answer (any exit but 0), None when it answered without a
/// schema that can be used, else the schema. A store that fails its check
/// exits 1 with nothing on standard output, so it lands on the error.
pub fn store_schema(out: &Output) -> Result<Option<i64>, String> {
    if !out.ok() {
        return Err(format!("tehas state check: {}", out.failure()));
    }
    let Ok(text) = std::str::from_utf8(&out.stdout) else {
        return Ok(None);
    };
    Ok(schema_of(text).ok())
}

/// Ask `factory` for its state store's schema through the backend, as the
/// factory's user. A command that could not run or did not answer in time
/// is the error, as a refusal is.
pub async fn read_store_schema<B: Backend>(
    backend: &B,
    factory: &str,
) -> Result<Option<i64>, String> {
    let args: Vec<String> = STATE_CHECK.iter().map(|a| (*a).to_owned()).collect();
    let out = backend
        .run(factory, &args)
        .await
        .map_err(|e| format!("tehas state check: {e}"))?;
    store_schema(&out)
}

/// Move `from`'s state into `m`, then what the move leaves behind: `tree` is
/// the tehas tree on the machine. Refuses a machine whose tehas lacks
/// `state-move` before anything is stopped or copied, and a source whose
/// units cannot be read too.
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
    let probe = as_user(m, ids, &m.home(), "", &["tehas", "api", "--json"]);
    let out = runner
        .ask(probe.program, &probe.args)
        .map_err(|e| format!("tehas api: {e}"))?;
    if !out.ok() {
        return Err(format!("tehas api: {}", out.failure()));
    }
    let api = factory_api::Api::parse(&String::from_utf8_lossy(&out.stdout))
        .map_err(|e| format!("tehas api: {e}"))?;
    if !api.has(FEATURE) {
        return Err(format!(
            "the machine's tehas has no {FEATURE}; move it to a release that has it first"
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
    run_steps(runner, &adopt_steps(m, ids, from, rehearse), say)?;

    let home = m.home();
    let check = as_user(
        m,
        ids,
        &home,
        "",
        &[
            "env",
            &format!("TEHAS_HOME={home}/tehas"),
            &format!("{home}/tehas/libexec/store"),
            "check",
        ],
    );
    let moved = "the state is on the machine";
    // A store that fails its check answers with exit 1 and a report, so the
    // report is read either way.
    let here = runner
        .ask(check.program, &check.args)
        .map_err(|e| format!("{moved}, but store check: {e}"))?;
    let here = String::from_utf8_lossy(&here.stdout);
    let source = if rehearse {
        None
    } else {
        Some(
            on_source(runner, from, "store check on the source", STORE_CHECK)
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
            "the source had {MCP_UNIT} enabled; here [workshop] and [concierge] decide it, with their keys"
        ));
    }
    run_steps(runner, &after_steps(m, ids, tree, &units), say)
}
