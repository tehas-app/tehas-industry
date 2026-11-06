//! The feed rule as the settings hold it now, told to pi at the head of each
//! pass.
//!
//! A session lives for hours, and its handover, the factory's notes and the
//! skill's lessons carry rules from one shift to the next. One such copy said
//! to treat the feed as off long after the settings had turned it on (#408).
//! So each pass reads `instance.env` again and puts the value and its source
//! in the pass's prompt, and that reading wins over any older copy.

use std::path::Path;

/// The setting in a factory's `instance.env` that turns tehas's feed on.
pub const VAR: &str = "TEHAS_MILLWRIGHT_FEED";

/// What the settings say of the feed, and where that was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub on: bool,
    /// The setting and the file, or why the file gave none.
    pub from: String,
}

impl Reading {
    /// The value as the skill's `MW_FEED` spells it.
    pub fn mw_feed(&self) -> &'static str {
        if self.on { "1" } else { "0" }
    }
}

/// The reading of `path`, given its text or why it did not read. On only
/// when the file reads and sets the feed to exactly 1: any doubt leaves the
/// first ready to a person.
pub fn reading(path: &Path, text: Result<&str, &str>) -> Reading {
    let path = path.display();
    match text {
        Err(why) => Reading {
            on: false,
            from: format!("{path} does not read: {why}"),
        },
        Ok(text) => match settings::env_value(text, VAR) {
            None => Reading {
                on: false,
                from: format!("{VAR} unset in {path}"),
            },
            Some(v) => Reading {
                on: v == "1",
                from: format!("{VAR}={v:?} in {path}"),
            },
        },
    }
}

/// Reads `path` now.
pub fn read(path: &Path) -> Reading {
    match std::fs::read_to_string(path) {
        Ok(text) => reading(path, Ok(&text)),
        Err(e) => reading(path, Err(&e.to_string())),
    }
}

/// The prompt for a pass: `pass`, then the feed as `now` reads it. `started`
/// is the `MW_FEED` pi was started with, which a settings change since has
/// made older than `now`.
pub fn pass_prompt(pass: &str, now: &Reading, started: Option<&str>) -> String {
    let state = if now.on { "on" } else { "off" };
    let value = now.mw_feed();
    let mut text = format!(
        "{pass}\n\nFeed: {state} (MW_FEED={value}), from {}, read for this pass. \
         This reading is the feed rule for this pass. Begin the pass's report with \
         `feed: {state}, from` and this source. A handover, a note, a lesson or a copy \
         of the skill that says otherwise is older than the settings: name it as stale \
         in the report and do not act on it.",
        now.from
    );
    if let Some(old) = started.filter(|s| *s != value) {
        text.push_str(&format!(
            " MW_FEED={old} in your environment is from when this session started, and \
             is older too: act on MW_FEED={value}."
        ));
    }
    text
}
