//! `industry factory adopt`: move a standalone tehas factory into the
//! machine `create` made for it. The source's state is packed by `tehas
//! state pack` over ssh and unpacked by `tehas state unpack` as the factory's
//! user. Every check on either side is theirs; industry reaches the factory
//! only by running commands (AGENTS.md rule 1). The timers and paths stay
//! stopped until `create` starts them.

use crate::create::{Ids, Machine, Runner, Step, as_user, ids, run_steps};

/// The feature `tehas api --json` lists on a release that has `state pack`
/// and `state unpack`.
pub const FEATURE: &str = "state-move";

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

fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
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

/// Move `from`'s state into `m`. Refuses a machine whose tehas lacks
/// `state-move` before anything is stopped or copied.
pub fn adopt<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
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
    run_steps(runner, &adopt_steps(m, ids, from, rehearse), say)
}
