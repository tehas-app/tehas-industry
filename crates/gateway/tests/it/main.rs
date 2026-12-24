//! gateway's integration tests, one binary: each file here is a module.
//! A test file of its own would link a program of its own, with every
//! dependency in it again.

mod binary;
mod config;
mod gaps_lock;
mod limits;
mod live;
mod proxy;
mod routes;
mod samples;
mod usage;
