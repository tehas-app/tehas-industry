//! The hold note: a factory a person drained or stopped through industry
//! carries one, so a millwright pass reads it as held on purpose and leaves
//! it alone, not as a factory that is down. It says since when, by whom and
//! why, and lives on the factory's Incus instance as `user.industry.drain`
//! does: industry's own record of the machine, never a factory file
//! (AGENTS.md rule 1), and kept while the machine is stopped.

use serde::{Deserialize, Serialize};

use crate::create::Runner;

/// The key on the factory's Incus instance that holds the note, as JSON.
pub const KEY: &str = "user.industry.hold";

/// Who a drain through the gate names: the chat asked for it.
pub const CHAT: &str = "the chat";

/// The longest reason kept, so a note stays one line in a report.
pub const REASON_MAX: usize = 200;

/// Who drained or stopped a factory, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    /// When the hold began, an ISO time in UTC. A stop keeps the time of
    /// the drain before it: the factory has been held since then.
    pub since: String,
    pub by: String,
    #[serde(default)]
    pub reason: Option<String>,
    /// The machine is stopped too, not only drained.
    #[serde(default)]
    pub stopped: bool,
}

impl Hold {
    /// The note as `industry status` and the sweep print it, after `held`.
    pub fn line(&self) -> String {
        let what = if self.stopped { "stopped" } else { "drained" };
        let why = self.reason.as_deref().unwrap_or("no reason given");
        format!("{what} since {} by {}: {why}", self.since, self.by)
    }
}

/// The gate's answer to `factory hold <p>`: `held` and the note, or `not
/// held`. The sweep reads the first word.
pub fn shown(hold: Option<&Hold>) -> String {
    match hold {
        Some(h) => format!("held {}", h.line()),
        None => "not held".to_owned(),
    }
}

/// Refuse a reason that would not stay one line of a report: empty, too
/// long, or with a control character.
pub fn check_reason(reason: &str) -> Result<(), String> {
    if reason.trim().is_empty() {
        return Err("--reason is empty".to_owned());
    }
    if reason.chars().count() > REASON_MAX {
        return Err(format!("--reason is longer than {REASON_MAX} characters"));
    }
    if reason.chars().any(char::is_control) {
        return Err(
            "--reason may not hold a tab, a line break or another control character".to_owned(),
        );
    }
    Ok(())
}

/// Who asks, as a note names them: a login, or `unknown`. Anything else
/// would let the environment write into a report.
pub fn who(login: Option<&str>) -> String {
    login
        .filter(|l| {
            !l.is_empty()
                && l.len() <= 64
                && l.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
        .unwrap_or("unknown")
        .to_owned()
}

fn incus<R: Runner>(runner: &R, args: &[&str]) -> Result<crate::backend::Output, String> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    runner
        .ask("incus", &args)
        .map_err(|e| format!("the hold note: incus config {}: {e}", args[1]))
}

fn done<R: Runner>(runner: &R, args: &[&str]) -> Result<(), String> {
    let out = incus(runner, args)?;
    if out.ok() {
        Ok(())
    } else {
        Err(format!(
            "the hold note: incus config {}: {}",
            args[1],
            out.failure()
        ))
    }
}

/// The note `name` carries, if any. A note that does not read is an error,
/// never no note. A machine that is not there holds none: the loop asks
/// for every factory of the settings, made or not.
pub fn read<R: Runner>(runner: &R, name: &str) -> Result<Option<Hold>, String> {
    let out = incus(runner, &["config", "get", name, KEY])?;
    if !out.ok() {
        if out.stderr.contains("not found") {
            return Ok(None);
        }
        return Err(format!(
            "the hold note: incus config get: {}",
            out.failure()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    serde_json::from_str(text)
        .map(Some)
        .map_err(|e| format!("the hold note on {name} does not read: {e}"))
}

/// Keep `hold` as `name`'s note.
pub fn write<R: Runner>(runner: &R, name: &str, hold: &Hold) -> Result<(), String> {
    let text = serde_json::to_string(hold).map_err(|e| format!("the hold note: {e}"))?;
    done(runner, &["config", "set", name, KEY, &text])
}

/// Forget `name`'s note.
pub fn clear<R: Runner>(runner: &R, name: &str) -> Result<(), String> {
    done(runner, &["config", "unset", name, KEY])
}

/// The note after a stop: the drain's, marked stopped, with the stop's
/// reason when it gives one. With no note before, `asked` is the note.
pub fn stopped(before: Option<Hold>, asked: Hold) -> Hold {
    match before {
        Some(h) => Hold {
            reason: asked.reason.or(h.reason),
            stopped: true,
            ..h
        },
        None => Hold {
            stopped: true,
            ..asked
        },
    }
}
