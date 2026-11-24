//! github-client's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod anonymous;
mod app;
mod cache;
mod client;
mod gh_login;
mod http;
mod legacy;
mod limit;
mod meter;
mod releases;
mod repo;
mod setup;
