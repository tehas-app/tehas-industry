//! A secret's file: read only when its mode says nobody else can read it,
//! and never empty.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// A secret from its file: readable by its owner only, and not empty. The
/// error names the file, never what is in it.
pub fn secret(path: &Path) -> Result<String, String> {
    let at = path.display();
    let meta = std::fs::metadata(path).map_err(|e| format!("{at}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{at}: not a regular file"));
    }
    if !owner_mode_ok(meta.permissions().mode()) {
        return Err(format!("{at}: a secret's file must be mode 600"));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{at}: {e}"))?;
    let value = text.trim();
    if value.is_empty() {
        return Err(format!("{at}: empty"));
    }
    Ok(value.to_owned())
}

/// Whether a secret's file of `mode` may be read by its owner alone: no
/// group or other bits, and no setuid, setgid or sticky bit. A secret's
/// file holds bytes and never runs, whatever its mode claims.
pub fn owner_mode_ok(mode: u32) -> bool {
    mode & 0o7077 == 0
}
