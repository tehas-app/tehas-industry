//! What a secret looks like, in one place: the shapes of tokens and keys,
//! the mask that hides them, the known secrets a process was given, and a
//! value that never prints.
//!
//! Pure and std only, so every crate can ask it, the GitHub adapter
//! included. Matching finds a value only as it stands. A secret encoded or
//! cut in two is not found, so this narrows a leak and does not rule one
//! out. The first layer stays: a process is not given a secret it does not
//! need.

mod find;
mod known;
mod secret;

#[doc(hidden)]
pub mod corpus;

pub use find::{Shape, find, holds_secret, mask};
pub use known::Known;
pub use secret::Secret;

/// What stands where a known secret was.
pub const REMOVED: &str = "[secret removed]";
/// What stands where a value that looks secret was.
pub const HIDDEN: &str = "[hidden]";

/// GitHub's tokens.
pub mod github {
    /// How GitHub's tokens start: a person's, an OAuth app's, a user-to-server
    /// one, an installation's, a refresh token and a fine-grained one.
    pub const PREFIXES: [&str; 6] = ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"];
}
