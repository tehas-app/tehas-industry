//! industry-wizard: the reading tools of the ticket wizard.
//!
//! The model matches an idea against a project's code, docs, memory and
//! issues with these functions. Every one of them only reads. The checkout
//! is the one place that runs `git`, and it never puts a token in an
//! argument or in the repository's configuration.

pub mod checkout;
pub mod issues;
pub mod memory;
pub mod read;

/// A token. No `Debug` and no `Display`, so it does not reach a log by
/// accident.
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Secret {
        Secret(text.into())
    }

    pub fn text(&self) -> &str {
        &self.0
    }
}

/// `owner/name` as GitHub allows it, and nothing else. A repository named
/// anywhere in this crate has passed this, so it cannot be a flag, a path
/// that climbs or a second URL.
pub fn valid_repo(repo: &str) -> bool {
    let part = |s: &str| {
        !s.is_empty()
            && s.len() <= 100
            && !s.starts_with('.')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    match repo.split_once('/') {
        Some((owner, name)) => part(owner) && part(name),
        None => false,
    }
}
