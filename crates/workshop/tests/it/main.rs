//! workshop's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod achievements_panel;
mod activity;
mod alerts;
mod ask_readers;
mod ask_tool;
mod attach;
mod browser;
mod chat_callers;
mod config;
mod fragment;
mod github_shaped;
mod host_bridge;
mod islands;
mod issues_kept;
mod kit;
mod liveness;
mod markdown_shown;
mod masked;
// mod obeya_api; held out: 14 laws, back with tehas-app/tehas-industry#2921
// mod obeya_routes; held out: 127 laws, back with tehas-app/tehas-industry#2921
mod openapi_answers;
mod pages;
mod ports_fake;
mod ports_forward;
mod program;
mod prototype_kit;
mod record;
mod route_snapshots;
mod samples;
mod secrets;
// mod serve; held out: 29 laws, back with tehas-app/tehas-industry#2921
mod shell_command;
mod support;
// mod ticket_page; held out: 97 laws, back with tehas-app/tehas-industry#2934
mod ticket_parts;
mod usage;
mod watch;
mod web;
