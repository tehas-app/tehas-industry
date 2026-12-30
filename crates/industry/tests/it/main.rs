//! industry's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod adopt_command;
mod annex_command;
mod attended;
mod disk_command;
mod gate;
mod host_cli;
mod host_fleet;
mod journal_command;
mod left_folders;
mod lifecycle_command;
mod millwright;
mod obeya_guide;
mod om;
mod om_kept;
mod plugin_command;
mod queue_check;
mod refused_command;
mod root_loads;
mod secrets_dir;
mod settings_pull;
mod status;
mod status_view_command;
mod supported;
mod usage_reconcile;
mod version;
mod workshop_command;
mod workshop_probe;
