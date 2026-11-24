//! The one way this workspace replaces a file whole.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// How many staging names one write tries before it gives up. A name is
/// taken only by a leftover of a process that died before its rename, or by
/// a file another hand put there.
const TRIES: u32 = 8;

/// Replace `path` with `contents`, so a reader sees the old file or the new
/// one and never half of either.
///
/// The contents are staged beside `path` under a hidden name of this process
/// and this call alone, made new at `mode` (less the umask) so a name that is
/// already there is never truncated or followed. The staged file is synced
/// before the rename, and that is the whole fsync rule: a crash keeps the old
/// file or the new one, never a torn one. The directory is not synced, so a
/// crash just after the rename may still bring back the old file.
///
/// A write that fails removes its staging file and leaves `path` as it was.
pub fn write_atomic(path: &Path, contents: &[u8], mode: u32) -> io::Result<()> {
    let (mut file, tmp) = stage(path, mode)?;
    let written = file
        .write_all(contents)
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            drop(file);
            fs::rename(&tmp, path)
        });
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

fn stage(path: &Path, mode: u32) -> io::Result<(fs::File, PathBuf)> {
    static N: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let mut last = None;
    for _ in 0..TRIES {
        let mut staged = OsString::from(".");
        staged.push(name);
        staged.push(format!(
            ".tmp.{}.{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let tmp = path.with_file_name(staged);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&tmp)
        {
            Ok(file) => return Ok((file, tmp)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.expect("at least one try"))
}
