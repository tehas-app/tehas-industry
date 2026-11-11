//! Which of the factory's events are news to its session.
//!
//! The dispatcher writes the same `skip` and `holding` lines on every poll,
//! and each event handed over starts a turn. A routine line is news once,
//! and again when its text changes or it comes back after `REPEAT_WINDOW`.
//!
//! Pure: the clock comes in, in seconds.

use std::collections::HashMap;

use factory_api::mcp::Event;
use serde_json::Value;

/// How long a routine line must stay away to be news again. Far longer
/// than a poll, so a line of every poll never gets that far.
pub const REPEAT_WINDOW: i64 = 30 * 60;

/// The kinds that repeat. Anything else, a kind this chat does not know
/// included, always goes through: a `done` must be acted on, and a repeated
/// `error` is the signal itself.
const ROUTINE: [&str; 6] = ["skip", "wait", "drop", "tidy", "refresh", "warn"];

#[derive(Debug, Default)]
pub struct News {
    /// When each routine line was last seen, by kind and text.
    seen: HashMap<(String, String), i64>,
}

impl News {
    pub fn is_news(&mut self, event: &Value, now: i64) -> bool {
        let Event {
            kind: Some(kind),
            text: Some(text),
            ..
        } = Event::of(event)
        else {
            return true;
        };
        let (kind, text) = (kind.as_str(), text.as_str());
        // As the skill's `follow`: a failure that repeats is the signal.
        if !ROUTINE.contains(&kind) || text.contains("failed") {
            return true;
        }
        self.seen.retain(|_, at| now - *at < REPEAT_WINDOW);
        self.seen
            .insert((kind.to_owned(), text.to_owned()), now)
            .is_none()
    }
}
