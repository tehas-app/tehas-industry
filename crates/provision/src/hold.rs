//! The hold note: a factory a person drained or stopped through industry
//! carries one, so a millwright pass reads it as held on purpose and leaves
//! it alone, not as a factory that is down. It says since when, by whom and
//! why, and lives on the factory's Incus instance as `user.industry.drain`
//! does: industry's own record of the machine, never a factory file
//! (AGENTS.md rule 1), and kept while the machine is stopped.

pub use wire::hold::Hold;

use crate::create::Runner;
use crate::machines::{Fault, MachineName, Machines, Note};

/// The key on the factory's Incus instance that holds the note, as JSON.
pub const KEY: &str = crate::incus::argv::HOLD_KEY;

/// Who a drain through the gate names: the chat asked for it.
pub const CHAT: &str = "the chat";

/// The longest reason kept, so a note stays one line in a report.
pub const REASON_MAX: usize = 200;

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

/// The machine of the factory `name`. Incus holds no machine by a name it
/// refuses, so a read finds none there, and a write says why.
pub(crate) fn machine(name: &str) -> Result<MachineName, String> {
    MachineName::new(name).map_err(|e| e.to_string())
}

/// The note `name` carries, if any. A note that does not read is an error,
/// never no note. A machine that is not there holds none: the loop asks
/// for every factory of the settings, made or not.
pub fn read<R: Runner>(runner: &R, name: &str) -> Result<Option<Hold>, String> {
    let Ok(m) = machine(name) else {
        return Ok(None);
    };
    let text = match runner.machines().note(&m, Note::Hold) {
        Ok(Some(text)) => text,
        Ok(None) | Err(Fault::NotFound(_)) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| format!("the hold note on {name} does not read: {e}"))
}

fn machine_to_write(name: &str) -> Result<MachineName, String> {
    machine(name).map_err(|e| format!("the hold note: {e}"))
}

/// Keep `hold` as `name`'s note.
pub fn write<R: Runner>(runner: &R, name: &str, hold: &Hold) -> Result<(), String> {
    let text = serde_json::to_string(hold).map_err(|e| format!("the hold note: {e}"))?;
    runner
        .machines()
        .set_note(&machine_to_write(name)?, Note::Hold, &text)
        .map_err(|e| e.to_string())
}

/// Forget `name`'s note.
pub fn clear<R: Runner>(runner: &R, name: &str) -> Result<(), String> {
    runner
        .machines()
        .clear_note(&machine_to_write(name)?, Note::Hold)
        .map_err(|e| e.to_string())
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
