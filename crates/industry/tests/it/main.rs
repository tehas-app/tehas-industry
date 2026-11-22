//! industry's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod common;

mod adopt_command;
mod bootstrap_download;
mod disk_command;
mod gate;
mod github_setup;
mod host_check;
mod host_cli;
mod host_creds;
mod host_fleet;
mod host_front;
mod host_init;
mod host_machine;
mod host_preflight;
mod host_release;
mod host_settings;
mod host_skill_repos;
mod host_upgrade;
mod journal_command;
mod lifecycle_command;
mod mcp_records;
mod millwright;
mod ops;
mod refused_command;
mod remanufacture;
mod secrets_dir;
mod status;
mod status_view_command;
mod supported;
mod version;
mod workshop_command;
mod workshop_probe;
