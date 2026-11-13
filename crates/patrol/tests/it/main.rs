//! patrol's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod common;

mod copy;
mod kev;
mod next;
mod parse;
mod provenance;
mod reach;
mod record;
mod sandbox;
mod scan;
mod settings_dir;
mod severity;
mod targets;
