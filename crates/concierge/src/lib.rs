//! industry-concierge: a customer service bot on a public factory's dashboard
//! (spec `docs/specs/2026-10-30-concierge.md`).
//!
//! This is the first part of the system open to anonymous people, so it is
//! built for a visitor who fully controls the model. No code here runs a
//! process, the model is given no secret and no write, and a factory is
//! reached only through its MCP server and public GitHub.

pub mod config;
pub mod draft;
pub mod gate;
pub mod github;
pub mod keeper;
pub mod limits;
pub mod model;
pub mod reach;
pub mod store;
pub mod tools;
pub mod turn;
pub mod web;
