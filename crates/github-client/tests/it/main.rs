//! github-client's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod anonymous;
mod app;
mod command_site;
mod fake;
mod gh_login;
mod remote;
mod repo_names;
mod setup;
mod text;
