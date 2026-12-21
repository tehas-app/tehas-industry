//! What the tokens of the code host start with, and the least that follows.
//!
//! Written by `cargo xtask tehas pull` from the vetted list in the vendored
//! folder, `api/plugins-default`. Never edit this file by hand: the check of
//! the vendored folder compares the two. The list also says which characters
//! follow a prefix. That is left out on purpose: it is narrower than a word
//! as `find` reads one (letters, digits, `_` and `-`), so a token that goes
//! on with another character would be missed, or its end would stay readable.

/// Each prefix, with how many characters must follow it.
#[rustfmt::skip]
pub(crate) const HOST: [(&str, usize); 6] = [
    ("ghp_", 16),
    ("gho_", 16),
    ("ghs_", 16),
    ("ghu_", 16),
    ("ghr_", 16),
    ("github_pat_", 16),
];
