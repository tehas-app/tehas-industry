//! The host's record of who drained a factory. The gate runs as an SSH
//! forced command, so its stderr goes back to the chat, and sudo's log holds
//! the command line without `SSH_ORIGINAL_COMMAND`. Each gate request, and
//! each drain, undrain and upgrade run from the command line, also leaves its
//! line in the host's journal through `logger`, where `journalctl -t <tag>`
//! reads it.

use chrono::{DateTime, SecondsFormat, Utc};

use crate::create::Runner;

/// The tag of the gate's lines: the chat's requests.
pub const GATE: &str = "industry-millwright-gate";
/// The tag of `industry factory drain`, `undrain` and `upgrade` run on the
/// host.
pub const FACTORY: &str = "industry-factory";

/// The most of the text that goes into the journal's line, in bytes: far under
/// what one argument of `logger` may hold.
const TEXT_MAX: usize = 4 * 1024;

/// The journal's line: the UTC time, then what was asked and how it ended.
/// The journal keeps its own time too; this one stays with the text when the
/// line is copied out of it. A machine's words are in the text: it is one
/// line without control characters, cut to [`TEXT_MAX`].
pub fn line(at: DateTime<Utc>, text: &str) -> String {
    let mut text = bounded::plain(text).replace('\n', " ");
    if text.len() > TEXT_MAX {
        text.truncate(text.floor_char_boundary(TEXT_MAX));
        text.push_str(" ... (cut)");
    }
    format!("{} {text}", at.to_rfc3339_opts(SecondsFormat::Secs, true))
}

/// `logger`'s arguments for `line` under `tag`. The line is one argument,
/// after `--`, so a line that starts with a dash is not read as an option.
pub fn args(tag: &str, line: &str) -> Vec<String> {
    ["-t", tag, "--", line].map(str::to_owned).to_vec()
}

/// Write `line` to the journal under `tag`. A journal that cannot be written
/// is an error for the caller to report; it does not undo what was done.
pub fn write(runner: &impl Runner, tag: &str, line: &str) -> Result<(), String> {
    let out = runner
        .ask("logger", &args(tag, line))
        .map_err(|e| format!("the journal: {e}"))?;
    if out.ok() {
        Ok(())
    } else {
        Err(format!("the journal: logger: {}", out.failure()))
    }
}
