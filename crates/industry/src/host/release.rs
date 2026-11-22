//! Industry's releases: the signature each file of a tag carries, made
//! with industry's own key (`deploy/minisign.pub`), not tehas's.
//! Obeya's releases too, which come from their own repository signed with
//! Obeya's own key, whose public half the settings name (`[obeya.release]`).
//! The names of the releases and their files are the layout's
//! ([`provision::layout::release`]).

use minisign_verify::{PublicKey, Signature};

use provision::layout::release::OBEYA_PROGRAM;

/// The key every release is signed with.
pub const PUBLIC_KEY: &str = include_str!("../../../../deploy/minisign.pub");

/// This program's version; its release is `v<version>`.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// This program's release tag, as `industry version` prints it: how a
/// laptop asks a host which release it runs.
pub fn tag() -> String {
    format!("v{}", version())
}

/// `data` is the release's `file` of `tag`, signed with `key`: the
/// signature is good and its trusted comment names that file of that tag,
/// so a signed file of another release or another product is refused.
pub fn verify_with(
    key: &str,
    data: &[u8],
    signature: &str,
    tag: &str,
    file: &str,
) -> Result<(), String> {
    verify_signed(key, data, signature, "industry", tag, file)
}

/// `data` is `product`'s release `file` of `tag`, signed with `key`, its
/// trusted comment `<product> <tag> <file>`.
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

/// `verify_with` the release key.
pub fn verify(data: &[u8], signature: &str, tag: &str, file: &str) -> Result<(), String> {
    verify_with(PUBLIC_KEY, data, signature, tag, file)
}

/// Whether `key` reads as a minisign public key.
pub fn is_key(key: &str) -> bool {
    PublicKey::decode(key).is_ok()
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

/// Where a program of a release goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Goes {
    /// On a host: installed, and put in place by an upgrade.
    Host,
    /// On the laptop, never a host.
    Laptop,
}

/// The programs a release carries, in the order the pack has them, from
/// the list the packer reads too (`crates/industry/src/release-programs`).
/// A line that names no place is refused, so the list cannot drift into a
/// shape nothing reads.
pub fn programs() -> Result<Vec<(&'static str, Goes)>, String> {
    include_str!("../release-programs")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(
            |l| match l.split_whitespace().collect::<Vec<_>>().as_slice() {
                [name, "host"] => Ok((*name, Goes::Host)),
                [name, "laptop"] => Ok((*name, Goes::Laptop)),
                _ => Err(format!(
                    "release-programs: {l:?} is not a program and host or laptop"
                )),
            },
        )
        .collect()
}

/// The programs of a release a host runs.
pub fn host_programs() -> Result<Vec<&'static str>, String> {
    Ok(programs()?
        .into_iter()
        .filter(|(_, g)| *g == Goes::Host)
        .map(|(p, _)| p)
        .collect())
}
