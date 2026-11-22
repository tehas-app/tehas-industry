//! industry's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod common;

mod adopt_command;
mod alerts;
mod bootstrap_download;
mod concierge;
mod disk_command;
mod gate;
mod github_setup;
mod host_check;
mod host_creds;
mod host_fleet;
mod host_front;
mod host_init;
mod host_machine;
mod host_names;
mod host_preflight;
mod host_release;
mod host_settings;
mod host_skill_repos;
mod host_upgrade;
mod journal_command;
mod lifecycle_command;
mod liveness;
mod r#loop;
mod mcp_records;
mod millwright;
mod obeya;
mod ops;
mod refresh;
mod refused;
mod remanufacture;
mod reviews;
mod status;
mod status_view;
mod supported;
mod usage;
mod usage_answer;
mod usage_db;
mod wizard;
mod workshop;
mod workshop_command;
