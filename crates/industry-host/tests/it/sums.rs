//! The `.sha256` line both release downloads check, as the tests write it.

/// `sha256sum`'s line for `file`, of `data`.
pub fn sum_line(file: &str, data: &str) -> String {
    use sha2::Digest;
    let hex: String = sha2::Sha256::digest(data.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{hex}  {file}\n")
}
