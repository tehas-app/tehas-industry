//! The one way this workspace makes a folder that other users go through.

use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// Make the folder `at` and those above it that are not there, each at 0755
/// whatever the umask of the process. A folder that is there keeps its mode.
pub fn make_open_folders(at: &Path) -> io::Result<()> {
    let missing: Vec<&Path> = at
        .ancestors()
        .take_while(|p| !p.as_os_str().is_empty() && !p.exists())
        .collect();
    fs::create_dir_all(at)?;
    for made in missing {
        fs::set_permissions(made, Permissions::from_mode(0o755))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_made_open_under_a_strict_umask() {
        if !testing::under_umask(
            "077",
            "folders::tests::a_folder_is_made_open_under_a_strict_umask",
        ) {
            return;
        }
        let dir = testing::TestDir::new("files-folders");
        fs::set_permissions(&dir, Permissions::from_mode(0o700)).unwrap();
        make_open_folders(&dir.join("a/b")).unwrap();
        let mode = |at: &Path| fs::metadata(at).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode(&dir.join("a")), 0o755, "the folder above");
        assert_eq!(mode(&dir.join("a/b")), 0o755, "the folder");
        assert_eq!(mode(&dir), 0o700, "one that was there");
    }
}
