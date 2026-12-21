//! A long-lived agent works in shifts: at the end of one it writes a handover
//! and a fresh agent takes over. `Shift` is all an agent gives to do so: its
//! prompts and its limits. The pacer decides when, the keeper carries it out.

use std::collections::BTreeMap;

use serde_json::json;

/// How one agent works in shifts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shift {
    /// A shift ends after this long, whatever the context.
    pub hours: u32,
    /// Or once the context reaches this, past `SHIFT_FLOOR_SECONDS`.
    pub context_tokens: u64,
    /// What asks the outgoing agent for its handover.
    pub handover_prompt: &'static str,
    /// What goes first in a new agent's first prompt.
    pub first_prompt: &'static str,
}

/// What ended a shift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Hours,
    Context,
    /// The agent started before the App's login was read.
    Login,
}

impl Why {
    pub fn as_str(self) -> &'static str {
        match self {
            Why::Hours => "hours",
            Why::Context => "context",
            Why::Login => "login",
        }
    }
}

/// How a shift went, for its record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShiftEnd {
    pub why: Why,
    pub minutes: i64,
    /// The highest reading of the shift. 0 means the model sends no usage.
    pub peak: u64,
    /// The reading as the agent's first pass settled, if one did.
    pub start_size: Option<u64>,
    /// The reading as the first prompt's turn settled, before any pass: what
    /// the handover and the last lines cost, apart from what the pass read.
    pub first_size: Option<u64>,
    /// The largest tool results from the agent's start until its first pass
    /// settled, largest first, at most `FIRST_TOOLS`.
    pub first_tools: Vec<ToolSize>,
}

/// One tool result and how much of it reached the context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSize {
    /// pi's name for the tool, e.g. `bash` or `read`.
    pub tool: String,
    /// The start of what it was asked, at most `HEAD_MAX` characters.
    pub head: String,
    /// The bytes of text in its result.
    pub bytes: u64,
}

/// How many tool results a shift record keeps.
pub const FIRST_TOOLS: usize = 5;
/// The longest command head kept, in characters.
pub const HEAD_MAX: usize = 80;

/// Adds `t` to `kept`, largest first, keeping at most `FIRST_TOOLS`. Among
/// equal sizes the earlier stays first.
pub fn keep_largest(kept: &mut Vec<ToolSize>, t: ToolSize) {
    let at = kept.partition_point(|k| k.bytes >= t.bytes);
    if at < FIRST_TOOLS {
        kept.insert(at, t);
        kept.truncate(FIRST_TOOLS);
    }
}

/// The least a shift runs before the context can end it, so a fresh agent
/// that starts near the limit changes at most twice an hour.
pub const SHIFT_FLOOR_SECONDS: i64 = 1800;
/// A shift the context ended sooner than this counts as short.
pub const SHIFT_SHORT_SECONDS: i64 = 3600;
/// The longest a hold lasts.
pub const HANDOVER_SECONDS: i64 = 600;
/// The longest handover kept, in characters. `HANDOVER_PROMPT` states it.
pub const HANDOVER_MAX: usize = 8000;
/// How long pi gets to exit once its stdin is closed.
pub const STOP_GRACE_SECONDS: u64 = 5;
/// This many short shifts in a row give `SHORT_NOTE`.
pub const SHORT_ALLOWED: u32 = 3;

pub const SHORT_NOTE: &str = "Shifts are ending early. The context limit may be too low.";
pub const NO_HANDOVER: &str = "Millwright changed shift without a handover.";
/// Stands in the first prompt for a handover when the agent had nothing to
/// hand over.
pub const NOTHING_TO_HAND_OVER: &str = "Nothing to hand over.";

/// `text` up to `HANDOVER_MAX` characters.
pub fn cut(text: &str) -> &str {
    match text.char_indices().nth(HANDOVER_MAX) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

/// One line of `<state>/shifts/<factory>.jsonl`, without the trailing LF.
/// `skills` is the release's skills commit, `repos` the commit of each
/// other repository whose skills the shift ran, by repository.
pub fn record(
    end: &ShiftEnd,
    ended: i64,
    handover: Option<&str>,
    skills: Option<&str>,
    repos: &BTreeMap<String, String>,
) -> String {
    json!({
        "ended": ended,
        "minutes": end.minutes,
        "why": end.why.as_str(),
        "peak": end.peak,
        "start_size": end.start_size,
        "first_size": end.first_size,
        "first_tools": end.first_tools.iter().map(|t| json!({
            "tool": t.tool,
            "head": t.head,
            "bytes": t.bytes,
        })).collect::<Vec<_>>(),
        "handover": handover,
        "skills": skills,
        "skill_repos": repos,
    })
    .to_string()
}

/// The skills commit in the text of a `COMMIT` file. Anything but a full
/// commit counts as unknown, so a torn or hand-edited file never reaches the
/// stats as if it were one.
pub fn skills_commit(text: &str) -> Option<String> {
    let t = text.trim_end();
    let full = t.len() == 40 && t.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    full.then(|| t.to_string())
}

/// The commit of each skills repository in the text of the `REPOS` file
/// beside the skills, by repository. A line without a full commit is left
/// out, as [`skills_commit`] leaves out a `COMMIT` without one.
pub fn skill_repos(text: &str) -> BTreeMap<String, String> {
    settings::installed_skill_repos(text)
        .into_iter()
        .map(|r| (r.repo, r.commit))
        .collect()
}

const HANDOVER_PROMPT: &str = "Your shift is ending and a fresh agent takes over from you. \
Do not start a pass or anything else. First record anything lasting in the memory: it does \
not belong in a handover.

Then reply with your handover. Give only what the memory and the code host do not already hold:

- what is in progress, what you are waiting for, and what you meant to do next;
- what the administrator has been told or asked and has not answered, so it is not said again;
- what the administrator told you to do or not to do that still holds;
- what happened since the last hourly report.

Write from the state of things now, not from any handover you were given. Leave out anything \
finished. Put what matters most first. Stay under 8000 characters: anything past that is cut.

Start no subagents. Your reply is read only by the next agent and never reaches the chat, so \
the rules on how you talk do not apply. If there is nothing to hand over, reply `NOTHING_NEW`.";

const FIRST_PROMPT: &str = "A new shift starts. What your predecessor left follows, then the \
chat's last lines. Take in what is there and carry on from it. Those lines have been dealt \
with: do not answer them again. Any message from the administrator still to answer comes after \
them, each under a line that says so. Give each such message a real answer, never `NOTHING_NEW`, and answer every one, not only the \
last. With no such message, reply `NOTHING_NEW` unless something you read is urgent.";

/// The millwright's shifts, with the limits from the settings.
pub fn millwright(hours: u32, context_tokens: u64) -> Shift {
    Shift {
        hours,
        context_tokens,
        handover_prompt: HANDOVER_PROMPT,
        first_prompt: FIRST_PROMPT,
    }
}
