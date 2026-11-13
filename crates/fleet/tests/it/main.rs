//! fleet's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.
//!
//! lock.rs, unlock.rs and rollout.rs stay binaries of their own. They drop
//! the `flock` and take it again at once, and a test here that starts a
//! process (git, the fake host's commands) forks with that file open: the
//! copy holds the lock until it execs, and the take fails.

mod common;

mod control;
mod init_keys;
mod plan;
mod plan_file;
mod pull_request;
mod push;
mod releases;
mod report;
mod ticket;
mod unit;
