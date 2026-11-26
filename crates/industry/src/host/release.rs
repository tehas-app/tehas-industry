//! Industry's releases: the files of a tag, and the signature each one
//! carries, made with industry's own key (`deploy/minisign.pub`), not tehas's.
//! Obeya's releases too, which come from their own repository signed with
//! Obeya's own key, whose public half the settings name (`[obeya.release]`).

use minisign_verify::{PublicKey, Signature};

/// Where the releases are published on GitHub, which the laptop's fleet
/// checks. Hosts download them from `crate::downloads`, with no credential.
pub const REPO: &str = "tehas-app/tehas-industry";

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

/// The programs of this release that a later major release may leave out.
/// Industry 2.0 drops the concierge and the patrol. Neither runs from the
/// host's `/usr/local/bin`: the concierge runs in its own container, and the
/// patrol is pushed into the workshop's. So an upgrade or a bootstrap to such
/// a release leaves the old copy where it is. Any other program a release
/// lacks still stops both.
pub const MAY_DROP: [&str; 2] = ["industry-concierge", "industry-patrol"];

/// The programs of [`MAY_DROP`] that release `tag` leaves out, by `has`. Only
/// a release of major version 2 or later may: a 1.x release without one is
/// broken, and fails as before. A tag that does not read as a version may
/// drop nothing.
pub fn dropped(tag: &str, has: impl Fn(&str) -> bool) -> Vec<&'static str> {
    // Digits only: `parse` alone would read `+2` as 2.
    let major = tag
        .strip_prefix('v')
        .and_then(|v| v.split('.').next())
        .filter(|m| !m.is_empty() && m.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|m| m.parse::<u64>().ok());
    if !major.is_some_and(|m| m >= 2) {
        return Vec::new();
    }
    MAY_DROP.into_iter().filter(|p| !has(p)).collect()
}

/// The programs of a release a host runs.
pub fn host_programs() -> Result<Vec<&'static str>, String> {
    Ok(programs()?
        .into_iter()
        .filter(|(_, g)| *g == Goes::Host)
        .map(|(p, _)| p)
        .collect())
}
