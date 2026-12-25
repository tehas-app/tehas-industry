//! The workshop's sign-in, and who is at a factory chat's controls. The
//! forge's side of a sign-in, its link and the code's exchange, is the
//! caller's (`Auth::start`, `Auth::finish`), so this crate names no GitHub
//! client.

mod auth;
mod caller;
mod ends;
pub mod presence;

pub use auth::*;
pub use caller::Caller;
pub use ends::Ends;
