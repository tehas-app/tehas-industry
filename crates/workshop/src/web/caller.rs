//! The host's proxy, through which people reach the Interface's program: the
//! workshop knows its address and its word, and tells them to that program
//! alone, in `hello`.

use std::net::Ipv4Addr;

/// The host's proxy: where its connections come from, and its word.
pub(super) struct Proxy {
    pub(super) ip: Ipv4Addr,
    pub(super) word: redact::Secret,
}
