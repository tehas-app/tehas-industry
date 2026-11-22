//! Industry's releases: the key each file of a tag is signed with
//! (`deploy/minisign.pub`), not tehas's, this program's version, and the
//! programs a release carries. The names of the releases and their files,
//! and the check of a signature, are the layout's
//! ([`provision::layout::release`]), which Obeya's container asks too.

use provision::layout::release::verify_signed;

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

/// `verify_with` the release key.
pub fn verify(data: &[u8], signature: &str, tag: &str, file: &str) -> Result<(), String> {
    verify_with(PUBLIC_KEY, data, signature, tag, file)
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
