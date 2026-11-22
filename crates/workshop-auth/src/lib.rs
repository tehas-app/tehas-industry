//! The workshop's sign-in, and who is at a factory chat's controls. The
//! forge's side of a sign-in is a [`SignIn`], which the workshop's GitHub
//! client implements, so this crate names no GitHub client.

mod auth;
pub mod presence;

pub use auth::*;
