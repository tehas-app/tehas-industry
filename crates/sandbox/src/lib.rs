//! The sandbox's rules (epic #1843): a person's own session on a factory's
//! line, entered through the front door at `sandbox.<domain>`. tehas-docs
//! `outputs/2026-11-26-sandbox-spec.md` is the spec.
//!
//! Who may enter (#1845, spec 3.1 and 5): a GitHub login, on a factory
//! whose sandbox is on, when GitHub says, asked at this connection as the
//! factory's acting App, that the login's own account is a person's and
//! has write permission or more on the factory's product repository.
//! Anything else is out: read-only access, an App's account, a login
//! GitHub has no account of, and any answer that cannot be read. The App
//! that asks is the factory's acting App, its installation on the
//! product repository, narrowed to reads: a factory with its own
//! `[adapter]` may have no installation of the industry's App there, so
//! the spec's "the industry's App" is read as this one. [`enter`] is the
//! decision, a pure function (AGENTS.md rules 2 and 4): no network, clock
//! or files in it, and nothing kept from one connection to the next, so a
//! person taken off the repository is out at their next one. [`ask`] is
//! the one question it needs, put to the identity port the caller hands
//! it.
//!
//! Nothing calls either yet: the front door (#1847) is what lets a person
//! in, and it asks this crate first.

mod ask;
mod enter;

pub use ask::ask;
pub use enter::{Answer, Entry, LEAST, Why, before_asking, enter};
