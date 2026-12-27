//! What of industry's own under `/etc` a program with a user of its own reads,
//! and the mode that lets it.

use std::fs::{self, Permissions};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use super::Layout;

/// The mode that lets the user of `group` read a file, or go through a folder,
/// that stands with `mode` and `owner`, its user and group. What is `root`'s
/// user's and group's was given to nobody, so it is opened to all. What is
/// root's and `group`'s is opened to that group alone. Anything else keeps its
/// mode: somebody gave it away, and says who gets in. No bit is taken.
fn opened(mode: u32, owner: (u32, u32), root: (u32, u32), group: Option<u32>, dir: bool) -> u32 {
    let bits = if dir { 0o055 } else { 0o044 };
    if owner == root {
        mode | bits
    } else if owner.0 == root.0 && Some(owner.1) == group {
        mode | (bits & 0o070)
    } else {
        mode
    }
}

/// The mode that `at` has to get before the user of the group named `group`
/// can use it, by the rule of [`opened`]; none where it stays as it is. So does
/// what is not there, and a link to a folder. A link to a file counts as the
/// file. Root is the owner of the folder the layout is put under.
pub fn mode_to_open(l: &Layout, at: &Path, group: &str) -> Option<u32> {
    let m = fs::metadata(at).ok()?;
    if !m.is_file() && !fs::symlink_metadata(at).ok()?.is_dir() {
        return None;
    }
    let root = fs::metadata(&l.root).ok()?;
    let groups = fs::read_to_string(l.root.join("etc/group")).unwrap_or_default();
    let gid = groups.lines().find_map(|line| {
        let mut fields = line.split(':');
        (fields.next() == Some(group)).then(|| fields.nth(1)?.parse().ok())?
    });
    let mode = m.mode() & 0o7777;
    let root = (root.uid(), root.gid());
    let to = opened(mode, (m.uid(), m.gid()), root, gid, m.is_dir());
    (to != mode).then_some(to)
}

/// Give `at` the mode of [`mode_to_open`], where it has to get one.
pub fn open_to(l: &Layout, at: &Path, group: &str) -> Result<(), String> {
    let Some(mode) = mode_to_open(l, at, group) else {
        return Ok(());
    };
    fs::set_permissions(at, Permissions::from_mode(mode))
        .map_err(|e| format!("{}: {e}", at.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_given_to_somebody_is_not_opened_to_all() {
        let (root, its, other) = ((0, 0), 990, 1000);
        let mut wrong = Vec::new();
        for (what, had, owner, file, dir) in [
            ("root's, closed", 0o600, root, 0o644, 0o655),
            ("root's, open to its group", 0o640, root, 0o644, 0o655),
            ("root's, open to write", 0o664, root, 0o664, 0o675),
            ("the group's, closed", 0o700, (0, its), 0o740, 0o750),
            ("the group's, open to it", 0o750, (0, its), 0o750, 0o750),
            ("another group's", 0o700, (0, other), 0o700, 0o700),
            ("another group's, open", 0o750, (0, other), 0o750, 0o750),
            ("the user's own", 0o700, (its, its), 0o700, 0o700),
            ("another user's", 0o700, (other, 0), 0o700, 0o700),
        ] {
            for (kind, want) in [("file", file), ("folder", dir)] {
                let got = opened(had, owner, root, Some(its), kind == "folder");
                if got != want {
                    wrong.push(format!(
                        "{what}, a {kind}: {had:o} gives {got:o}, not {want:o}"
                    ));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
