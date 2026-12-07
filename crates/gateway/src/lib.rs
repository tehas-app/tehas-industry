//! The model gateway (spec `docs/specs/2026-10-17-industry.md`, "The model
//! gateway"; the choice of our own proxy over LiteLLM is in
//! `docs/gateway-check/`).
//!
//! It listens on plain HTTP; the front proxy in front of it holds the
//! certificate.

pub mod config;
mod gaps;
mod limit;
pub mod live;
pub mod proxy;
pub mod records;
pub mod usage;
