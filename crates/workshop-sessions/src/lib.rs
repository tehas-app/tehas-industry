//! The workshop's sessions: one pi per factory, what paces it, what it is
//! told and what is kept out of what it says. A session keeps its lines
//! through [`session::Keep`], which the workshop's store implements, so this
//! crate owns no store and serves no page.
//!
//! Readers name these items at the root, not by module path: the five
//! modules below the kept ones are crate-private, and every item a reader
//! calls has a name here. The kept five stay modules because they are the
//! crate's own organization; a reader reaching past the root reaches nothing.

pub mod ask;
pub mod pacer;
pub mod relay;
pub mod rpc;
pub mod session;

mod leftovers;
mod line;
mod scratch;
mod shell;
mod shift;

pub use ask::{
    Ask, CHOICES, OPTIONS_MAX, ROWS_MAX, Row, TEXT_MAX, WAITS_HEAD, WAITS_HOLD_SECONDS, WaitRow,
    Waits, deck, from_report, link, open_row, options, parse_row, parse_waits, waited_seconds,
    waits_of,
};
pub use leftovers::{MARK_ENV, kill, mark, marked};
pub use line::{Kind, Line, fold};
pub use pacer::{
    Action, DONE_PROMPT, HELD_LABEL, IMPROVE_PROMPT, Input, PASS_PROMPT, Pacer, REPORT_PROMPT,
    STRANDED_PROMPT, Schedule, TRIAGE_PROMPT, UNANSWERED_PROMPT, quote_sender, sender_frame,
};
pub use relay::{HEAD, Relay, key, listen_addr};
pub use rpc::{
    FromPi, GUARD_HOLD, QUIET, ToPi, Turn, guard_hold, is_quiet, parse, skill_read, tool_call,
    tool_result,
};
pub use scratch::{
    MEMORY_TMP, Reading, TMP_WARN, Watch, clear_stale, dir, empty, human, make, root, size,
};
pub use session::agent_line;
pub use session::{
    AGENT_ENV, AGENT_LINE_MAX, AgentLaunch, AgentStart, AppLogin, Keep, KeptEnv, Left, Passed,
    RECENT, RESUME_CUT, RESUME_HEAD, RESUME_LINE_MAX, RESUME_MAX, Reach, SYSTEM, Session, Sink,
    Spec, agent_told, agent_told_line, app_logins, beat_path, carried, day, pi_args, pi_env,
    pi_settings, read_agent_line, read_beat, resume, skills_dir,
};
pub use shell::{BOUND_ENV, PiShell, bound, leads_group, run, stopped};
pub use shift::{
    FIRST_TOOLS, HANDOVER_MAX, HANDOVER_SECONDS, HEAD_MAX, NO_HANDOVER, NOTHING_TO_HAND_OVER,
    SHIFT_FLOOR_SECONDS, SHIFT_SHORT_SECONDS, SHORT_ALLOWED, SHORT_NOTE, STOP_GRACE_SECONDS, Shift,
    ShiftEnd, ToolSize, Why, cut, keep_largest, millwright, record, skill_repos, skills_commit,
};
