//! workshop's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod activity;
mod agent;
mod alerts;
mod annex_door;
mod ask_readers;
mod ask_tool;
mod chat_callers;
mod config;
mod fragment;
mod host_bridge;
mod inside;
mod inside_annexes;
mod inside_answers;
mod inside_calls;
mod inside_frame;
mod inside_framed_calls;
mod inside_held;
mod inside_menu;
mod inside_people;
mod inside_presses;
mod inside_public;
mod inside_reads;
mod inside_relay;
mod inside_routes;
mod inside_seen;
mod inside_sign_in;
mod inside_some_of_several;
mod inside_state_boards;
mod inside_state_streams;
mod inside_state_ways;
mod inside_states;
mod inside_streams;
mod issues_kept;
mod landing_reads;
mod liveness;
mod markdown_shown;
mod masked;
mod mill;
mod obeya_api;
mod obeya_routes;
mod one_word;
mod openapi_answers;
mod own_right;
mod pages;
mod pages_frozen;
mod parts_escaped;
#[allow(dead_code)]
// the parts of this rig that only the modules the test binary keeps out read, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
mod ports_fake;
#[allow(dead_code)]
// the parts of this rig that only the modules the test binary keeps out read, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
mod ports_forward;
mod program;
mod prototype_kit;
mod reads_as_app;
mod reads_no_conflict;
mod record;
mod route_snapshots;
mod samples;
mod secrets;
mod sent_keys;
mod serve;
mod shell_command;
#[allow(dead_code)]
// the parts of this rig that only the modules the test binary keeps out read, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
mod site_shaped;
mod starts;
#[allow(dead_code)]
// the parts of this rig that only the modules the test binary keeps out read, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
mod support;
mod ticket_page;
#[allow(dead_code)]
// the parts of this rig that only the modules the test binary keeps out read, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
mod watch;
mod web;
