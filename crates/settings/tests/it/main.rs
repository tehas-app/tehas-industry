//! settings's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod atomic;
mod caller_key;
mod edit;
mod envfile;
mod release_gate;
mod release_parse;
mod rewrite;
mod secrets;
mod settings;
