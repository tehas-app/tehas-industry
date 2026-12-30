//! millwright's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod github_reach;

mod adapter_docs;
mod approvals;
mod audit_agent;
mod blockers;
mod environment;
mod factory;
mod factory_board;
mod factory_read;
mod file_issue;
mod hold;
mod industry;
mod item;
mod item_verbs;
mod mcp_client;
mod mcp_records;
mod mcp_verbs;
mod mem;
mod memory_part;
mod mw_env;
mod origins;
mod overlap;
mod pseudonym;
mod pulls;
mod records_shaping;
mod release;
mod reserved;
mod rules;
mod run;
mod seam;
mod session_road;
mod skill_core;
mod stale;
mod tickets;
mod unreached;
