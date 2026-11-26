//! fleet's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod common;

mod control;
mod init_keys;
mod lock;
mod plan;
mod plan_file;
mod push;
mod report;
mod report_wire;
mod rollout;
mod ticket;
mod unit;
mod unlock;
