//! The `.sha256` line both release downloads check, as the tests write it.

/// `sha256sum`'s line for `file`, of `data`.
pub fn sum_line(file: &str, data: &str) -> String {
    sum_line_bytes(file, data.as_bytes())
}

/// `sum_line`, of bytes rather than text.
pub fn sum_line_bytes(file: &str, data: &[u8]) -> String {
    use sha2::Digest;
    let hex: String = sha2::Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{hex}  {file}\n")
}
