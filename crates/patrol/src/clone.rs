//! A target's lockfiles at its newest release tag, from its local clone,
//! for `industry-patrol next`. The same reference and the same lockfiles
//! as a scan reads, without the scan.

use std::collections::BTreeMap;
use std::path::Path;

use crate::scan::{blob, default_branch, git, lockfiles, newest_release};
use crate::sha256_hex;

/// A sha256 per lockfile at the clone's newest release tag (its default
/// branch without one), by path.
pub fn lockfile_hashes(clone: &Path) -> Result<BTreeMap<String, String>, String> {
    let tags = git(clone, &["tag", "--list"])?;
    let tags: Vec<&str> = tags.lines().collect();
    let reference = newest_release(&tags).unwrap_or_else(|| default_branch(clone));
    let commit = git(
        clone,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{reference}^{{commit}}"),
        ],
    )
    .map_err(|_| format!("{}: no commit at {reference}", clone.display()))?
    .trim()
    .to_owned();
    let tree = git(clone, &["ls-tree", "-r", "-z", "--name-only", &commit])?;
    let paths: Vec<&str> = tree.split('\0').filter(|p| !p.is_empty()).collect();
    let mut out = BTreeMap::new();
    for path in lockfiles(&paths) {
        let bytes = blob(clone, &commit, &path)?;
        out.insert(path, sha256_hex(&bytes));
    }
    Ok(out)
}
