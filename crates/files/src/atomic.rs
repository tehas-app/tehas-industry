//! The one way this workspace replaces a file whole.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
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
/// and this call alone, made new so a name that is already there is never
/// truncated or followed. The file has `mode`, whatever the umask of the
/// process: the staged file is made no wider, and is given all of `mode`
/// before a byte is in it and before the rename. The staged file is synced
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
    // The mode first: a file given away may no longer be this process's to
    // change.
    let kept = file
        .set_permissions(fs::Permissions::from_mode(mode))
        .and_then(|()| match owner {
            Some((uid, gid)) => std::os::unix::fs::fchown(&file, Some(uid), Some(gid)),
            None => Ok(()),
        });
    let written = kept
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

/// The staged file of `path`, made new and empty at `mode` less the umask.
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
    use std::os::unix::fs::MetadataExt;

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

    fn mode(file: &Path) -> u32 {
        fs::metadata(file).unwrap().permissions().mode() & 0o7777
    }

    /// Each write gives its file the mode it asks, and stages it no wider: an
    /// umask that takes much away takes nothing from the file, and one that
    /// takes nothing away opens no secret, not while it is written either.
    fn each_write_has_its_mode(of: &str) {
        let dir = testing::TestDir::new("files-umask");
        let me = fs::metadata(&dir).unwrap();
        let me = (me.uid(), me.gid());
        let mut wrong = Vec::new();
        for asked in [0o600, 0o640, 0o644, 0o755] {
            let file = dir.join(format!("{asked:o}"));
            let count = AtomicU64::new(0);
            let (_, tmp) = stage(&file, asked, &count).unwrap();
            if mode(&tmp) & !asked != 0 {
                wrong.push(format!("staged for {asked:o}: {:o}", mode(&tmp)));
            }
            for (by, done) in [
                ("write_atomic", write_atomic(&file, b"x", asked)),
                ("counted", write_atomic_counted(&file, b"x", asked, &count)),
                ("owned", write_atomic_owned(&file, b"x", asked, me)),
            ] {
                done.unwrap();
                if mode(&file) != asked {
                    wrong.push(format!("{by} asked {asked:o}: {:o}", mode(&file)));
                }
            }
        }
        assert!(wrong.is_empty(), "under the umask {of}: {wrong:?}");
    }

    #[test]
    fn a_strict_umask_takes_nothing_from_a_write() {
        if testing::under_umask(
            "077",
            "atomic::tests::a_strict_umask_takes_nothing_from_a_write",
        ) {
            each_write_has_its_mode("077");
        }
    }

    #[test]
    fn an_open_umask_widens_no_write() {
        if testing::under_umask("000", "atomic::tests::an_open_umask_widens_no_write") {
            each_write_has_its_mode("000");
        }
    }

    /// The staged file has its mode when it takes its place: after the rename
    /// nothing of it changes, so no reader meets it with another mode.
    #[test]
    fn a_file_takes_its_place_with_its_mode() {
        use nix::sys::inotify::{AddWatchFlags, InitFlags, Inotify};
        if !testing::under_umask("077", "atomic::tests::a_file_takes_its_place_with_its_mode") {
            return;
        }
        let dir = testing::TestDir::new("files-order");
        let file = dir.join("f.json");
        let seen = Inotify::init(InitFlags::IN_NONBLOCK).unwrap();
        let of = AddWatchFlags::IN_ATTRIB | AddWatchFlags::IN_MOVED_TO;
        seen.add_watch(dir.path(), of).unwrap();
        write_atomic(&file, b"x", 0o644).unwrap();
        let did: Vec<_> = seen.read_events().unwrap().iter().map(|e| e.mask).collect();
        assert_eq!(
            did,
            [AddWatchFlags::IN_ATTRIB, AddWatchFlags::IN_MOVED_TO],
            "the mode is set once, before the file takes its place"
        );
    }
}
