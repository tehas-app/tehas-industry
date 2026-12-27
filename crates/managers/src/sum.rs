//! The sha-256 of a text.

use sha2::Digest;
use tehas_ports::Sha256;

pub(crate) fn sha256(text: &str) -> Sha256 {
    let sum = sha2::Sha256::digest(text.as_bytes());
    let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
    Sha256::new(hex).expect("a sha-256 is 64 hex digits")
}
