//! industry-host's integration tests, one binary: each file here is a
//! module. A test file of its own would link a program of its own, with
//! every dependency in it again.

mod common;

mod adapter_app_setup;
mod adapter_handshake;
mod annex_key;
mod bootstrap_download;
mod chat_copies;
mod client_pairs;
mod cut_upgrade;
mod doctor_given;
mod doctor_project;
mod handed;
mod host_annexes;
mod host_check;
mod host_creds;
mod host_front;
mod host_init;
mod host_machine;
mod host_plugins;
mod host_preflight;
mod host_release;
mod host_settings;
mod host_upgrade;
mod host_view_lists;
mod new_mcp_key;
mod ops;
mod read_pass;
mod secrets_lock;
mod settings_pull;
mod sockets;
mod sums;
mod way_back;
