//! The names of industry's releases and their files, and Obeya's: where
//! Obeya's are released and where industry's are downloaded from, what a tag's files are called for an architecture,
//! the line of a file's `.sha256`, Obeya's declaration of the APIs it
//! needs, and the signature each file carries:
//! industry's made with industry's own key, Obeya's with Obeya's. This
//! program's own version and industry's key are `host::release`'s.

use minisign_verify::{PublicKey, Signature};

/// Where industry's releases are downloaded from with no credential, and
/// the reads of them (tehas-industry#1824).
pub use crate::downloads::{ROOT, download, latest, read_latest, url};
use sha2::{Digest, Sha256};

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

/// What every front of tehas's releases is called before its tag.
pub const TEHAS_FRONT: &str = "tehas-front-";

/// tehas's release tarball of a tag: what industry installs on a factory's
/// machine and what the vendoring takes its files from.
pub fn tehas_tarball(tag: &str) -> String {
    format!("tehas-{tag}-linux-x86_64.tar.gz")
}

/// tehas's front of a tag: a small `tehas` for a machine that runs no
/// factory.
pub fn tehas_front(tag: &str) -> String {
    format!("{TEHAS_FRONT}{tag}-linux-x86_64")
}

/// Where Obeya's releases are.
pub const OBEYA_REPO: &str = "tehas-app/tehas-annex-obeya";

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

/// Obeya's declaration of a tag and its signature: the industry APIs and
/// versions the release needs and serves, one file per tag, not per
/// architecture, signed with Obeya's key like the tarball
/// (docs/specs/2026-12-01-ui-layer.md, section 11.4).
pub fn obeya_requires(tag: &str) -> [String; 2] {
    let r = format!("{OBEYA_PROGRAM}-{tag}-requires.json");
    [r.clone(), format!("{r}.minisig")]
}

/// `data` has the SHA-256 that `line`, the release's `<file>.sha256`, names.
/// The line must be exactly the one `sha256sum <file> > <file>.sha256`
/// writes, as industry's and Obeya's releases do: `<hex>  <file>\n`, the hex
/// 64 lowercase digits, alone. Anything else is refused, never read loosely.
pub fn sum_matches(line: &[u8], file: &str, data: &[u8]) -> Result<(), String> {
    let named = named_sum(line, file).ok_or_else(|| {
        format!(
            "{file}.sha256 is not the line sha256sum writes for {file}: 64 lowercase hex \
             digits, two spaces, the file's name and a newline, alone"
        )
    })?;
    let hex: String = Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if hex.as_bytes() != named {
        return Err(format!(
            "{file}: its SHA-256 is not the one {file}.sha256 names"
        ));
    }
    Ok(())
}

/// The hex `line` names for `file`, if it is `sha256sum`'s line for it.
/// The one reader of that format: a package index line is checked with it
/// too (tehas-industry#2527), so no second one is written.
pub fn named_sum<'a>(line: &'a [u8], file: &str) -> Option<&'a [u8]> {
    let hex = line
        .strip_suffix(b"\n")?
        .strip_suffix(file.as_bytes())?
        .strip_suffix(b"  ")?;
    let is_hex = hex.len() == 64
        && hex
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b));
    is_hex.then_some(hex)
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
