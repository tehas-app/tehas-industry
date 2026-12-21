//! industry-loop's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod adapter;
mod alerts;
mod asked;
mod control;
mod events;
mod liveness;
mod r#loop;
mod refresh;
mod refused;
mod reviews;
mod sandbox;
mod status_view;
mod tick_refresh;
mod usage;
mod usage_answer;
mod usage_db;
