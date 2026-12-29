//! Millwright: decides on parked issues from outside the factories (spec,
//! "Millwright"). It reads GitHub and its own tickets index, asks a model
//! through the gateway, and acts on GitHub as its own account. Every start it
//! asks for is the factory's `tehas start`, on a person's approval.
//!
//! The rules are the script's, in pure functions with their own tests:
//! [`facts::read`] says what millwright may decide on an issue, and
//! [`check::check`] holds the model's answer to that.
//!
//! The crate also builds `industry-millwright`, the millwright skill's
//! helper: the verbs that hold logic for the skill's scripts (`factory`,
//! `overlap`, `stuck`, `titles`, `stale`, `held`,
//! `approvals`, `file-issue`, `reserved`, `release`, `audit-agent`), the
//! ten neutral item verbs that answer themselves on tehas's ports
//! (`change`, `issue`, `branch`, `epics`, `list`, `edit`, `comment`,
//! `mark`, `open`, `close`), and the
//! memory's verbs,
//! all of `mw-mem` (`mem`). It starts no cycle;
//! the factory's dispatcher does.

mod approvals;
mod audit_agent;
mod blockers;
mod by_hand;
pub mod check;
mod comment;
// The process environment as text (IND-G10 N8-1).
mod environment;
mod factory;
pub mod facts;
mod file_issue;
mod hold;
mod item;
pub mod marker;
pub mod mem;
mod not_read;
mod origins;
mod overlap;
mod pseudonym;
mod pulls;
// The `millwright-decisions` and `millwright-inbox` records of `industry-mcp`,
// read from this crate's own tickets index (#1952). Private, its items named
// at the root below, so millwright keeps D4's five public modules.
mod records;
mod release;
mod reserved;
mod run;
// How millwright reaches GitHub through tehas's ports (I4 slice 14).
mod site;
mod stale;
mod sweep;
pub mod tickets;

pub use environment::{NotUnicode, process_vars, unicode_vars};
// The items the binary, the tests and the other crates name, named at the
// root by list, no glob. A name two modules declare is spelled here with its
// module's word (the wire crate's `UsageSeconds` precedent); each keeps its
// declared name in its own module. The batch run's own `run` keeps the bare
// name: its module word is the name itself.
pub use approvals::{
    Digest, Kind as ApprovalsKind, NEVER_EDITED, READ_MAX, SHOWN_MAX, Stop, Waiting, digest,
    parse_record, read as approvals_read, split, verb,
};
pub use audit_agent::{
    Kept, Kind as AuditAgentKind, Layout, bwrap_args, credential_in,
    dropped as audit_agent_dropped, environment, forbidden, passed_names, probe, probe_at,
    refused as audit_agent_refused, run as audit_agent_run,
};
pub use blockers::blockers;
pub use by_hand::NOT_POSTED;
pub use comment::{markers, question_of, render};
pub use factory::read::{
    Follow, Found as ReadFound, Listed, Part as ReadPart, cycle_lines, cycles, disk_lines, epic,
    eras_report, held, image_eras, last_end, last_runs, line_time, mark_refused, mark_time,
    mark_words, part_line, refused as read_refused, status_lines,
};
pub use factory::{
    Chain, Env, MCP_STATUS_JSON, Next, Park, ParkReads, Sites, SweepReads, chain, park,
    park_evidence, queued, run as factory_run, stops, sweep,
};
pub use file_issue::{
    ADAPTER_FAILED, BAD_USAGE, Finding, IN_AUDIT, MARKER, NoSite, Places as FileIssuePlaces,
    SETTINGS, Settings as FileIssueSettings, TOKEN, USAGE, Verb, comment, file, parse,
    refused_in_audit, run as file_issue_run, search,
};
pub use hold::{line as hold_line, live};
pub use item::{
    Call as ItemCall, NOT_READ, Settings as ItemSettings, Verb as ItemVerb, WRITE_FAILED,
    parse as item_parse, refused_in_audit as item_refused_in_audit, run as item_run,
};
pub use not_read::NotRead;
pub use origins::{Origin, PartOf, read_history};
pub use overlap::{
    Change, FILES_MAX, Found as OverlapFound, Kind as OverlapKind, LINE_MAX, Line, Running, exit,
    line as overlap_line, meets, overlap, paths, shared,
};
pub use pseudonym::{Places as PseudonymPlaces, run as pseudonym_run};
pub use pulls::{
    Checks, PULLS_MAX, ago, api_of, cap_of, checks_of, factorys, is_login, keep, stuck_of,
};
pub use records::{
    Citation, Decision, KINDS, Left, PRECEDENTS_MAX, RECORDS_MAX, Records, STOP_LABEL,
    Said as RecordsSaid, Store, TEXT_MAX, cited, decisions, inbox, is_kind, is_sig, readable,
    said_text, then,
};
pub use release::{
    Closer, Io, Memory, Part as ReleasePart, Stands, TagFacts, TagState, Tracker,
    run as release_run, stamp, state_line, tag_reading,
};
pub use reserved::{
    NotDropped, Settings as ReservedSettings, added, dropped as reserved_dropped, rewritten,
    run as reserved_run, settings,
};
pub use run::{DELTA_MAX, HostStart, NotStarted, Report, gateway, run, sync};
pub use site::{
    API_SETTING, BATCH, OPERATOR, Operator, Said, read_hold, runtime as site_runtime,
    say as say_once, set_adapter_rows,
};
pub use stale::{
    Ask, AskOutcome, Item, Kind as StaleKind, LIST_MAX, QUESTION, REFRESHING, RUNNING, STOPPED,
    Touch, asks, hours, read as stale_read, stale,
};
pub use sweep::run as sweep_run;
