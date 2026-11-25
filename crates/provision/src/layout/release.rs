//! The names of industry's releases and their files, and Obeya's: where
//! each is released, and what a tag's files are called for an
//! architecture, and the signature each file carries: industry's made with
//! industry's own key, Obeya's with Obeya's. This program's own version and
//! industry's key are `host::release`'s.

use minisign_verify::{PublicKey, Signature};

/// Where the releases are.
pub const REPO: &str = "tehas-app/tehas-industry";

/// `uname -m` as a release's architecture.
pub fn arch(uname_m: &str) -> Result<&'static str, String> {
    match uname_m.trim() {
        "x86_64" | "amd64" => Ok("x86_64"),
        "aarch64" | "arm64" => Ok("aarch64"),
        other => Err(format!("no release is built for {other}")),
    }
}

/// The tarball of a tag for an architecture.
pub fn tarball(tag: &str, arch: &str) -> String {
    format!("industry-{tag}-linux-{arch}.tar.gz")
}

/// The tarball, its hash and its signature.
pub fn files(tag: &str, arch: &str) -> [String; 3] {
    let t = tarball(tag, arch);
    [t.clone(), format!("{t}.sha256"), format!("{t}.minisig")]
}

/// Where Obeya's releases are.
pub const OBEYA_REPO: &str = "tehas-app/tehas-obeya";

/// Obeya's program, the one file its tarball must hold.
pub const OBEYA_PROGRAM: &str = "tehas-obeya";

/// Obeya's tarball of a tag for an architecture.
pub fn obeya_tarball(tag: &str, arch: &str) -> String {
    format!("{OBEYA_PROGRAM}-{tag}-linux-{arch}.tar.gz")
}

/// Obeya's tarball, its hash and its signature.
pub fn obeya_files(tag: &str, arch: &str) -> [String; 3] {
    let t = obeya_tarball(tag, arch);
    [t.clone(), format!("{t}.sha256"), format!("{t}.minisig")]
}

/// `data` is `product`'s release `file` of `tag`, signed with `key`, its
/// trusted comment `<product> <tag> <file>`: the signature is good and names
/// that file of that tag, so a signed file of another release or another
/// product is refused.
fn verify_signed(
    key: &str,
    data: &[u8],
    signature: &str,
    product: &str,
    tag: &str,
    file: &str,
) -> Result<(), String> {
    let key = PublicKey::decode(key).map_err(|e| format!("the release key: {e}"))?;
    let sig = Signature::decode(signature).map_err(|e| format!("{file}'s signature: {e}"))?;
    key.verify(data, &sig, false)
        .map_err(|e| format!("{file}: the signature does not hold: {e}"))?;
    let want = format!("{product} {tag} {file}");
    if sig.trusted_comment() != want {
        return Err(format!(
            "{file}: signed as {:?}, not as {want:?}",
            sig.trusted_comment()
        ));
    }
    Ok(())
}

/// Whether `key` reads as a minisign public key.
pub fn is_key(key: &str) -> bool {
    PublicKey::decode(key).is_ok()
}

/// `data` is industry's release `file` of `tag`, signed with `key`: its
/// trusted comment is `industry <tag> <file>`, so Obeya's files, and
/// industry's of another tag, are refused.
pub fn verify_industry(
    key: &str,
    data: &[u8],
    signature: &str,
    tag: &str,
    file: &str,
) -> Result<(), String> {
    verify_signed(key, data, signature, "industry", tag, file)
}

/// `data` is Obeya's release `file` of `tag`, signed with Obeya's `key`: its
/// trusted comment is `tehas-obeya <tag> <file>`, so industry's own files,
/// and Obeya's of another tag, are refused.
pub fn verify_obeya(
    key: &str,
    data: &[u8],
    signature: &str,
    tag: &str,
    file: &str,
) -> Result<(), String> {
    verify_signed(key, data, signature, OBEYA_PROGRAM, tag, file)
}
