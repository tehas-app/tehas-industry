//! Industry's releases: the key each file of a tag is signed with
//! (`deploy/minisign.pub`), not tehas's, the check of a downloaded tarball
//! against its `.sha256`, and the programs a release carries. This
//! program's version is the binary's (`industry::version`), passed in
//! where it is compared. The names of the releases and their
//! files, and the check of a signature with a given key, are the layout's
//! (`provision::layout`), which Obeya's container asks too.

use std::path::Path;

use provision::layout::{files, sum_matches, verify_industry};

/// The key every release is signed with.
pub const PUBLIC_KEY: &str = include_str!("../../../deploy/minisign.pub");

/// `data` is industry's release `file` of `tag`, signed with the release
/// key ([`verify_industry`]).
pub fn verify(data: &[u8], signature: &str, tag: &str, file: &str) -> Result<(), String> {
    verify_industry(PUBLIC_KEY, data, signature, tag, file)
}

/// The tarball of `tag` for `arch` downloaded into `dir` has the SHA-256
/// its `.sha256` there names, written as `sha256sum` writes it
/// ([`sum_matches`]). A second check beside the signature, made right after
/// the download: a sum that is missing, does not read or does not match
/// stops it before the signature is checked or anything is unpacked.
pub(crate) fn sum_holds(dir: &Path, tag: &str, arch: &str) -> Result<(), String> {
    let [tarball, sum, _] = files(tag, arch);
    let data = std::fs::read(dir.join(&tarball)).map_err(|e| format!("{tarball}: {e}"))?;
    let line = std::fs::read(dir.join(&sum)).map_err(|e| format!("{sum}: {e}"))?;
    sum_matches(&line, &tarball, &data)
}

/// Where a program of a release goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Goes {
    /// On a host: installed, and put in place by an upgrade.
    Host,
    /// On the laptop, never a host.
    Laptop,
    /// Nowhere: a stub of a program that is gone, packed because an older
    /// industry's upgrade installs it by name (#2868).
    Gone,
}

/// The programs a release carries, in the order the pack has them, from
/// the list the packer reads too (`crates/industry/src/release-programs`).
/// A line that names no place is refused, so the list cannot drift into a
/// shape nothing reads.
pub fn programs() -> Result<Vec<(&'static str, Goes)>, String> {
    include_str!("../../industry/src/release-programs")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(
            |l| match l.split_whitespace().collect::<Vec<_>>().as_slice() {
                [name, "host"] => Ok((*name, Goes::Host)),
                [name, "laptop"] => Ok((*name, Goes::Laptop)),
                [name, "gone"] => Ok((*name, Goes::Gone)),
                _ => Err(format!(
                    "release-programs: {l:?} is not a program and host, laptop or gone"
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

/// The programs an earlier release put on a host that a later one dropped:
/// the 1.x concierge's, which runs nowhere once its container is gone, and
/// `industry upgrade` goes ahead only then ([`crate::upgrade::container_left`]);
/// and the 2.0 ticket wizard's (#2745), which the host never runs: it was
/// only copied into the wizard's container from here. A stub of it is in
/// the release still ([`Goes::Gone`]), and goes from the host the same way.
const DROPPED: [&str; 2] = ["industry-concierge", "industry-wizard"];

/// Of [`DROPPED`], each program `listed`, a release's host programs, does
/// not name: what `init --units-only` takes away.
pub fn left_behind(listed: &[&str]) -> Vec<&'static str> {
    DROPPED
        .into_iter()
        .filter(|p| !listed.contains(p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // The download writes every file whole or not at all, so no test
    // through it can make a file there fail to read: this one asks
    // `sum_holds` itself.
    #[test]
    fn a_sum_or_tarball_that_does_not_read_is_refused() {
        let [tarball, sum, _] = files("v0.2.0", "x86_64");
        let dir = testing::TestDir::new("industry-sum-holds");
        let e = sum_holds(&dir, "v0.2.0", "x86_64").unwrap_err();
        assert!(e.starts_with(&format!("{tarball}: ")), "{e}");
        std::fs::write(dir.join(&tarball), "a file").unwrap();
        let e = sum_holds(&dir, "v0.2.0", "x86_64").unwrap_err();
        assert!(e.starts_with(&format!("{sum}: ")), "{e}");
    }
}
