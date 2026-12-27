//! factory-api's tests. They live in the crate, not in `tests/`, because
//! they read items the crate keeps to itself: its public items are the ones
//! industry's other crates and the end-to-end tests use, and semver holds
//! them from 1.0.

mod adapter_row;
mod answer;
mod disk;
mod factory;
mod factory_api;
mod host_message;
mod mcp;
mod order;
mod plugin_features;
mod plugin_skills;
mod question;
mod refresh;
mod running_plugin;
mod session;
mod settings_rules;
mod start;
mod store;
mod tehas_samples;
mod unknown_values;
mod version;
