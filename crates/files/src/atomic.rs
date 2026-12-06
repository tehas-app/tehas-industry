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
pub const TRIES: u32 = 8;

/// The count that makes each staged name of [`write_atomic`] new in this
/// process.
static STAGED: AtomicU64 = AtomicU64::new(0);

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
    write_atomic_counted(path, contents, mode, &STAGED)
}

/// [`write_atomic`], its staged names numbered from `count` in place of the
/// one count of this process. A caller that keeps a count of its own can
/// name the staged files a write will try; the names stay
/// `.<name>.tmp.<pid>.<n>`, so two counts of one process may meet on a name,
/// which is then passed over as any taken name is.
pub fn write_atomic_counted(
    path: &Path,
    contents: &[u8],
    mode: u32,
    count: &AtomicU64,
) -> io::Result<()> {
    write_staged(path, contents, mode, count, None)
}

/// [`write_atomic`], the staged file given `owner`, a user and a group by
/// their numbers, before it is renamed over `path`: the file a root process
/// writes in a folder of another user's stays that user's, as it was.
pub fn write_atomic_owned(
    path: &Path,
    contents: &[u8],
    mode: u32,
    owner: (u32, u32),
) -> io::Result<()> {
    write_staged(path, contents, mode, &STAGED, Some(owner))
}

fn write_staged(
    path: &Path,
    contents: &[u8],
    mode: u32,
    count: &AtomicU64,
    owner: Option<(u32, u32)>,
) -> io::Result<()> {
    let (mut file, tmp) = stage(path, mode, count)?;
    let owned = match owner {
        Some((uid, gid)) => std::os::unix::fs::fchown(&file, Some(uid), Some(gid)),
        None => Ok(()),
    };
    let written = owned
        .and_then(|()| file.write_all(contents))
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

fn stage(path: &Path, mode: u32, count: &AtomicU64) -> io::Result<(fs::File, PathBuf)> {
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
            count.fetch_add(1, Ordering::Relaxed)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A staged name of this process, numbered `n`.
    fn staged(file: &Path, n: u64) -> PathBuf {
        let name = file.file_name().unwrap().to_str().unwrap();
        file.with_file_name(format!(".{name}.tmp.{}.{n}", std::process::id()))
    }

    #[test]
    fn a_counted_write_names_its_staged_files_from_its_count() {
        let dir = testing::TestDir::new("files-counted");
        let file = dir.join("f.json");
        fs::write(staged(&file, 5), "leftover").unwrap();
        let count = AtomicU64::new(5);
        write_atomic_counted(&file, b"new", 0o600, &count).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // Name 5 was taken, so it was passed over and kept; 6 was renamed.
        assert_eq!(fs::read_to_string(staged(&file, 5)).unwrap(), "leftover");
        assert!(!staged(&file, 6).exists());
        assert_eq!(count.load(Ordering::Relaxed), 7);
    }

    #[test]
    fn a_counted_write_with_every_name_taken_fails_and_removes_nothing() {
        let dir = testing::TestDir::new("files-counted-full");
        let file = dir.join("f.json");
        for n in 0..u64::from(TRIES) {
            fs::write(staged(&file, n), "leftover").unwrap();
        }
        let e = write_atomic_counted(&file, b"new", 0o600, &AtomicU64::new(0)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert!(!file.exists());
        for n in 0..u64::from(TRIES) {
            assert_eq!(fs::read_to_string(staged(&file, n)).unwrap(), "leftover");
        }
    }
}
