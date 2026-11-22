//! A secret's file: read only when its mode says nobody else can read it,
//! and never empty.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

/// A secret from its file: readable by its owner only, and not empty. The
/// error names the file, never what is in it.
pub fn secret(path: &Path) -> Result<String, String> {
    read_secret(path, |mode, _| mode & 0o077 == 0, "mode 600")
}

/// A secret a service reads through its group: mode 600, or 640 and root's,
/// as `concierge create` writes them, and not empty. The error names the
/// file, never what is in it.
pub fn group_secret(path: &Path) -> Result<String, String> {
    read_secret(path, group_mode_ok, "mode 600, or 640 and root's")
}

/// Whether a secret's file of `mode` owned by `uid` may be read: nobody but
/// its owner can read it, or it is root's and only its group can read it.
pub fn group_mode_ok(mode: u32, uid: u32) -> bool {
    mode & 0o077 == 0 || (uid == 0 && mode & 0o037 == 0)
}

fn read_secret(path: &Path, ok: fn(u32, u32) -> bool, rule: &str) -> Result<String, String> {
    let at = path.display();
    let meta = std::fs::metadata(path).map_err(|e| format!("{at}: {e}"))?;
    if !ok(meta.permissions().mode(), meta.uid()) {
        return Err(format!("{at}: a secret's file must be {rule}"));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{at}: {e}"))?;
    let value = text.trim();
    if value.is_empty() {
        return Err(format!("{at}: empty"));
    }
    Ok(value.to_owned())
}
