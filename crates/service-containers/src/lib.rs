//! The services' containers on the host: the workshop's, the wizard's and
//! Obeya's, each made or brought up to date by its `create`, with its units;
//! the toolchain the workshop's container pins (`Toolchain`, from the
//! factory's versions); and the host's names, the
//! Caddy routes to them (`names::apply`). Each container's steps are
//! provision's. The host's records (the skills repositories) and industry's
//! version are read by the caller and passed in, so nothing here reads one
//! of its own.

pub mod annex;
mod machine;
pub mod names;
pub mod obeya;
mod service;
pub mod toolchain;
pub mod wizard;
pub mod workshop;
