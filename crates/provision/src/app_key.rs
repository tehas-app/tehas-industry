//! A factory's own copy of the key of the adapter's app: which file its
//! release reads, whether that is the key the host holds, and what goes with a
//! key that is replaced (tehas-app/tehas-industry#3426). Neither key leaves its
//! place to be compared, and what a machine answers is only ever told: no step
//! is left out for it.

use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::create::{
    APP_KEYS, Machine, Runner, Step, as_user, instance_on_machine, takes_adapter_app_id,
};
use crate::machines::{Ended, Ids, Run, Secret};

/// The settings that name a key file of the factory's own choice, the one of
/// 2.2 and the one of 2.1.
const KEY_SETTINGS: [&str; 2] = ["TEHAS_ADAPTER_APP_KEY", "TEHAS_GITHUB_APP_KEY"];

/// What begins each script that touches a key file: `ok` ends the script
/// where `$1` is no plain file of the user that it can read, or is longer than
/// any key. Nothing is opened before it is known to be a file.
macro_rules! plain_key {
    () => {
        "ok() { [ -f \"$1\" ] && [ ! -L \"$1\" ] || exit 4; \
         [ -O \"$1\" ] && [ -r \"$1\" ] || exit 5; \
         [ \"$(wc -c < \"$1\")\" -le 65536 ] || exit 6; }; "
    };
}

/// What begins each script that asks whether `$1`, an `instance.env`, has a
/// line that names a key file of the factory's own ([`KEY_SETTINGS`]). The
/// settings of a host refuse such a line, so industry pushes none.
macro_rules! named {
    () => {
        "named() { [ -f \"$1\" ] && grep -v '^[[:space:]]*#' -- \"$1\" \
         | grep -Eq 'TEHAS_(ADAPTER|GITHUB)_APP_KEY'; }; "
    };
}

/// Ends with 7 where its argument, an `instance.env`, names a key file.
pub const KEY_NAMED_SH: &str = concat!(named!(), "if named \"$1\"; then exit 7; fi");

/// Ends with 0 where each of its arguments is a plain key file or not there.
pub const KEYS_PLAIN_SH: &str = concat!(
    plain_key!(),
    "for f do if [ -e \"$f\" ] || [ -L \"$f\" ]; then ok \"$f\"; fi; done"
);

/// Prints the SHA-256 of its standard input and the first of the files after
/// `$1` that is there, or ends with 3 where none is, and with 7 where `$1`, the
/// `instance.env`, names another.
pub const KEY_SUM_SH: &str = concat!(
    plain_key!(),
    named!(),
    "if named \"$1\"; then exit 7; fi; shift; for f do if [ -e \"$f\" ] || [ -L \"$f\" ]; then ok \"$f\"; \
     { cat; head -c 65537 < \"$f\"; } | sha256sum | cut -c 1-64; exit; fi; done; exit 3"
);

/// The programs of the machine alone, none that its user put before them.
const PLAIN_PATH: &str = "/usr/sbin:/usr/bin:/sbin:/bin";

/// How long the machine may work on one answer about a key.
const SUM_LIMIT: Duration = Duration::from_secs(10);

/// The names under which tehas `release` looks for its key in
/// `~/.config/tehas`, the one it reads first in front: 2.1 knows the first of
/// [`APP_KEYS`] alone.
pub fn read_at(release: &str) -> Vec<&'static str> {
    let [old, new] = APP_KEYS;
    if takes_adapter_app_id(release) {
        vec![new, old]
    } else {
        vec![old]
    }
}

/// How the key a factory reads stands beside the host's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beside {
    Same,
    Other,
    /// The factory has no key file.
    Missing,
    /// No answer that says it, and why: in words of industry's own.
    NotKnown(&'static str),
}

/// Whether the key that a factory of `release` reads on `m` is `pem`. The
/// machine is given 32 fresh random bytes, as hex digits on standard input, and
/// answers the SHA-256 of that text and its file: an answer of before is of no
/// use, and the sum of the key alone is never made. A machine can lie about
/// itself, so the answer is for telling a person.
pub fn beside<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    release: &str,
    pem: &Secret,
) -> Beside {
    use Beside::NotKnown;
    let mut fresh = [0; 32];
    if ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut fresh).is_err() {
        return NotKnown("this host has no random bytes");
    }
    let fresh = hex(&fresh);
    let sum = |key: &str| {
        hex(&Sha256::new()
            .chain_update(&fresh)
            .chain_update(key)
            .finalize())
    };
    let files = [vec![instance_env(m)], paths(m, &read_at(release))].concat();
    let Ok(mut run) = m.user_run(ids, "/", &script(KEY_SUM_SH, &files)) else {
        return NotKnown("the question could not be made");
    };
    for (name, value) in &mut run.env {
        if name.as_str() == "PATH" {
            PLAIN_PATH.clone_into(value);
        }
    }
    let run = Run {
        stdin: Some(Secret::new(fresh.clone())),
        ..run.limited(SUM_LIMIT)
    };
    // The words of a failure can be the machine's: none is passed on.
    let Ok(ran) = m.exec(runner, &run) else {
        return NotKnown("the machine gave no answer");
    };
    match ran.ended {
        Ended::Exit(0) => {}
        Ended::Exit(3) => return Beside::Missing,
        Ended::Exit(4) => return NotKnown("its key is no plain file"),
        Ended::Exit(5) => return NotKnown("its key is not a file its user owns and can read"),
        Ended::Exit(6) => return NotKnown("its key file is longer than a key"),
        Ended::Exit(7) => return NotKnown("its instance.env names a key file of its own"),
        Ended::GuestLimit => return NotKnown("the machine did not answer in time"),
        _ => return NotKnown("the machine could not tell"),
    }
    let said = ran.stdout.strip_suffix(b"\n").unwrap_or(&ran.stdout);
    let digit = |b: &u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    if said.len() != 64 || !said.iter().all(digit) {
        NotKnown("the machine answered something else")
    } else if said == sum(pem.expose()).as_bytes() {
        Beside::Same
    } else if said == sum("").as_bytes() {
        NotKnown("the machine read no key")
    } else {
        Beside::Other
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `names` in the `~/.config/tehas` of `m`.
fn paths(m: &Machine<'_>, names: &[&str]) -> Vec<String> {
    let at = |n: &&str| format!("{}/.config/tehas/{n}", m.home());
    names.iter().map(at).collect()
}

/// `sh` running `script` with `args`.
fn script<'a>(script: &'a str, args: &'a [String]) -> Vec<&'a str> {
    let mut cmd = vec!["sh", "-c", script, "key"];
    cmd.extend(args.iter().map(String::as_str));
    cmd
}

/// The setting of `text`, a factory's `instance.env`, that names a key file
/// anywhere but where industry writes one, or in a line that does not say it
/// plainly. Such a file is the factory's own to replace.
pub(crate) fn named_elsewhere(text: &str, user: &str) -> Option<&'static str> {
    let ours = APP_KEYS.map(|n| format!("/home/{user}/.config/tehas/{n}"));
    let plain = |line: &str, name: &str| {
        settings::env_value(line, name).is_some_and(|v| v.is_empty() || ours.contains(&v))
    };
    KEY_SETTINGS.into_iter().find(|name| {
        text.lines()
            .filter(|l| !l.trim_start().starts_with('#') && l.contains(name))
            .any(|l| !plain(l, name))
    })
}

fn instance_env(m: &Machine<'_>) -> String {
    format!("{}/instance.env", instance_on_machine(m.user))
}

/// Whether the `instance.env` on the machine has the factory read its key from
/// a file of its own.
pub(crate) fn names_its_own<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
) -> Result<bool, String> {
    let env = [instance_env(m)];
    let run = m.user_run(ids, &m.home(), &script(KEY_NAMED_SH, &env))?;
    match m.exec(runner, &run).map(|ran| ran.ended) {
        Ok(Ended::Exit(0)) => Ok(false),
        Ok(Ended::Exit(7)) => Ok(true),
        _ => Err("whether its instance.env names a key file is not known".to_owned()),
    }
}

/// Err where a key file of the factory is no plain file of its user, or a
/// token folder no folder: then nothing is replaced. It only looks, and passes
/// on no word of the machine's.
pub(crate) fn look<R: Runner>(runner: &R, m: &Machine<'_>, ids: Ids) -> Result<(), String> {
    let keys = |code| match code {
        4 => Some("one of github-app.pem and adapter-app.pem is there and is no plain file"),
        5 => Some(
            "one of github-app.pem and adapter-app.pem is not a file that the factory's user \
             owns and can read",
        ),
        6 => Some("one of github-app.pem and adapter-app.pem is longer than any key"),
        _ => None,
    };
    let ask = |what: &str, cmd: &[&str], means: &dyn Fn(i32) -> Option<&'static str>| {
        let run = m.user_run(ids, &m.home(), cmd)?;
        let ran = m
            .exec(runner, &run)
            .map_err(|_| format!("{what}: the machine gave no answer"))?;
        let why = match ran.ended {
            Ended::Exit(0) => return Ok(()),
            Ended::Exit(code) => means(code),
            _ => None,
        };
        Err(format!(
            "{what}: {}",
            why.unwrap_or("the machine could not tell")
        ))
    };
    let files = paths(m, &APP_KEYS);
    ask(
        "look at the factory's key",
        &script(KEYS_PLAIN_SH, &files),
        &keys,
    )?;
    let args = tokens_args(m, "look");
    let cmd = script(TOKENS_GONE_SH, &args);
    ask("look at the factory's tokens", &cmd, &tokens_mean)
}

/// The folders in `~/tehas/state` where a factory keeps the tokens it made with
/// its key, under the names of 2.1 and those of 2.2 and later. The logins that
/// people gave are in others (`github-logins`, `adapter-logins`).
const TOKEN_FOLDERS: [&str; 13] = [
    "github",
    "github-cycle",
    "github-session",
    "github-access",
    "github-release",
    "adapter-cycle",
    "adapter-session",
    "adapter-lend",
    "adapter-access",
    "adapter-read",
    "adapter-release",
    "git-read",
    "git-push",
];

/// How many seconds the lock of one folder is waited for: a mint waits half as
/// long for it itself.
const LOCK_WAIT: &str = "60";

/// Takes the tokens out of the folders `$4` and on of the folder `$3`, each
/// under the lock that a mint there holds, waited for `$2` seconds: a mint at
/// work has kept its token by then, and one that begins later reads the key in
/// place. With `look` for `$1` it changes nothing. A lock that is no plain file
/// is not opened.
pub const TOKENS_GONE_SH: &str = "do=$1 wait=$2 at=$3; shift 3; \
    command -v flock > /dev/null || exit 7; \
    for n do d=$at/$n; \
    if [ ! -e \"$d\" ] && [ ! -L \"$d\" ]; then continue; fi; \
    if [ -L \"$d\" ] || [ ! -d \"$d\" ]; then exit 4; fi; \
    if [ ! -w \"$d\" ] || [ ! -x \"$d\" ]; then exit 4; fi; \
    if [ -L \"$d/lock\" ]; then exit 5; fi; \
    if [ -e \"$d/lock\" ] && [ ! -f \"$d/lock\" ]; then exit 5; fi; \
    if [ -e \"$d/lock\" ] && [ ! -w \"$d/lock\" ]; then exit 5; fi; \
    for t in token token.expires token.app token.new token.expires.new; do \
    if [ -d \"$d/$t\" ] && [ ! -L \"$d/$t\" ]; then exit 8; fi; done; \
    [ \"$do\" = drop ] || continue; \
    ( exec 9>> \"$d/lock\" || exit 5; flock -w \"$wait\" 9 || exit 6; \
    cd -- \"$d\" && rm -f -- token token.expires token.app token.new token.expires.new ) || exit; \
    done";

fn tokens_args(m: &Machine<'_>, act: &str) -> Vec<String> {
    let state = format!("{}/tehas/state", m.home());
    let mut args = vec![act.to_owned(), LOCK_WAIT.to_owned(), state];
    args.extend(TOKEN_FOLDERS.map(str::to_owned));
    args
}

/// What an exit of [`TOKENS_GONE_SH`] means.
fn tokens_mean(code: i32) -> Option<&'static str> {
    match code {
        4 => Some(
            "a token folder of ~/tehas/state is a link, no folder, or not one that the factory's \
             user can change",
        ),
        5 => Some(
            "the lock of a token folder of ~/tehas/state is no plain file of the factory's user",
        ),
        6 => Some(
            "the lock of a token folder of ~/tehas/state was held for a minute: something in the \
             factory still makes a token",
        ),
        7 => Some("the machine has no flock, so no token folder can be locked"),
        8 => Some("a token of ~/tehas/state is a folder"),
        _ => None,
    }
}

/// The step that drops each token the factory made, so that the next one is
/// made with the key in place. It may run twice.
pub(crate) fn drop_tokens(m: &Machine<'_>, ids: Ids, what: &str) -> Result<Step, String> {
    let args = tokens_args(m, "drop");
    let step = as_user(m, ids, &m.home(), what, &script(TOKENS_GONE_SH, &args))?;
    let codes = (4..=8).filter_map(|code| Some((code, tokens_mean(code)?)));
    Ok(codes
        .fold(step, |step, (code, means)| step.exit_means(code, means))
        .alone())
}
