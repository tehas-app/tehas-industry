//! provision's integration tests, one binary: each file here is a module.
//! The tests that run the built `industry` program stay in industry's.

mod common;

mod adapter;
mod adapter_cert;
mod address;
mod adopt;
mod archive;
mod backend;
mod copies;
mod create;
mod disk;
mod downloads;
mod factory_disk;
mod fakes_guard;
mod incus;
mod journal;
mod lifecycle;
mod machine_acts;
mod machine_laws;
mod plugin_push;
mod release;
mod releases;
mod root_settings;
mod supported_release;
mod units;
mod upstream_push;
