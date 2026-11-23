//! concierge's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod facts;
mod old_draft;

mod browser;
mod config;
mod draft;
mod gate;
mod limits;
mod no_shell;
mod reach;
mod serve;
mod store;
mod tools;
mod turn;
mod web;
