//! `industry millwright-gate`: the one command the chat's SSH key may run on
//! the host (spec `2026-10-29-millwright-chat.md`, "Changing: industry").
//! What the chat asked for arrives as `SSH_ORIGINAL_COMMAND`, text the chat
//! wrote, so it is matched whole against the few forms allowed and never
//! handed to a shell.

/// A request the gate allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gated {
    /// What `industry status --json` prints.
    Status,
    Drain(String),
    Undrain(String),
}

/// The exit code of a refusal, apart from 78 (settings) and 64 (arguments),
/// so the chat can tell a request the gate will never allow from one that
/// failed.
pub const REFUSED: u8 = 77;

/// The request in `command`: exactly `status --json`, `factory drain <p>` or
/// `factory undrain <p>`, words split on single spaces, with `<p>` one of
/// the chat's factories. Anything else is refused, with what was refused.
pub fn parse(command: &str, chat: &settings::Chat) -> Result<Gated, String> {
    let words: Vec<&str> = command.split(' ').collect();
    let factory = |name: &str| {
        if chat.factories.iter().any(|f| f == name) {
            Ok(name.to_owned())
        } else {
            Err(format!(
                "refused {}: {name:?} is not a factory of [chat]",
                shown(command)
            ))
        }
    };
    match words.as_slice() {
        ["status", "--json"] => Ok(Gated::Status),
        ["factory", "drain", p] => factory(p).map(Gated::Drain),
        ["factory", "undrain", p] => factory(p).map(Gated::Undrain),
        _ => Err(format!(
            "refused {}: only status --json, factory drain <project> and factory undrain <project>",
            shown(command)
        )),
    }
}

/// The longest request shown in the log, so a long one cannot flood it.
const SHOWN: usize = 200;

/// `command` as the log shows it: quoted with its control characters escaped,
/// so a newline in it cannot forge a second log line, and cut to `SHOWN`.
pub fn shown(command: &str) -> String {
    let cut: String = command.chars().take(SHOWN).collect();
    let more = if cut.len() < command.len() { "..." } else { "" };
    format!("{cut:?}{more}")
}
