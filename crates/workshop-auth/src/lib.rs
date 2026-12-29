//! What the workshop and its sync know of a signed-in person, and who is at a
//! factory chat's controls. The forge's side of a sign-in, its link and the
//! code's exchange, is the workshop's, so this crate names no GitHub client.

mod auth;
mod ends;
pub mod presence;

pub use auth::*;
pub use ends::Ends;
