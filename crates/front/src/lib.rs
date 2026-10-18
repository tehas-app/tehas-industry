//! The front proxy and the login (spec `docs/specs/2026-10-17-industry.md`,
//! "Dashboards and the login"; the rules are those of tehas's 2026-10-16
//! multi-project draft).
//!
//! | Name | Goes to |
//! | --- | --- |
//! | `login.<domain>` | the sign-in service, here |
//! | `<project>.<domain>` | the factory's docs server, port 8080 of its machine |
//! | `uat-<n>.`, `lab-<n>.`, `lab.<project>.<domain>` | the factory's edge router, port 8081 |
//!
//! It listens on plain HTTP. Caddy in front of it on the same machine holds
//! the certificates, one wildcard per project, and passes the Host header
//! on as it is. The cookies are `__Host-` cookies, which a browser keeps
//! only from HTTPS, so the proxy is never reached by a visitor without it.

pub mod access;
pub mod cookie;
pub mod github;
pub mod health;
pub mod machine;
pub mod route;
pub mod secrets;
pub mod server;
pub mod session;
pub mod token;
pub mod util;
