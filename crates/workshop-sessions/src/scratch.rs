//! Each millwright session's scratch: the `TMPDIR` its pi gets.
//!
//! The workshop's `/tmp` is a tmpfs, so whatever is written there counts
//! against the container's memory. A session's scratch lives on disk under
//! the state directory instead, at `<state>/tmp/<factory>`. It is emptied
//! when a shift ends and when the session starts, and at service start the
//! scratch of a factory no longer configured is removed.
//!
//! [`Watch`] reads the size of `/tmp` and of the scratch, and says so once
//! `/tmp` grows near the memory limit.

use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

/// The tmpfs the workshop's container mounts, which counts as memory.
pub const MEMORY_TMP: &str = "/tmp";

/// How large `/tmp` may grow before the chat and the log hear of it: a
/// quarter of the container's 4 GiB, which leaves room for the service
/// and every pi.
pub const TMP_WARN: u64 = 1 << 30;

/// Where every session's scratch is.
pub fn root(state: &Path) -> PathBuf {
    state.join("tmp")
}

/// The scratch of `factory`'s session: its pi's `TMPDIR`.
pub fn dir(state: &Path, factory: &str) -> PathBuf {
    root(state).join(factory)
}

/// Makes `dir` and any parent, readable by the workshop's user only.
pub fn make(dir: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

/// Removes everything in `dir` and keeps `dir`. Says how many bytes it held.
/// A missing `dir` held nothing. A link is removed, never followed. What
/// cannot be removed is left and the first error is returned.
pub fn empty(dir: &Path) -> io::Result<u64> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut held = 0;
    let mut first = None;
    for entry in entries {
        let removed = entry.and_then(|e| {
            let path = e.path();
            held += size(&path);
            remove(&path)
        });
        if let Err(e) = removed {
            first.get_or_insert(e);
        }
    }
    first.map_or(Ok(held), Err)
}

/// Removes from `root` every entry that is not the scratch of one of
/// `live`. Says which it removed, or what it could not.
pub fn clear_stale(root: &Path, live: &[String]) -> Vec<Result<PathBuf, String>> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if live.iter().any(|f| name.to_str() == Some(f.as_str())) {
            continue;
        }
        let path = entry.path();
        out.push(
            remove(&path)
                .map(|()| path.clone())
                .map_err(|e| format!("{}: {e}", path.display())),
        );
    }
    out
}

fn remove(path: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(path)?.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// The bytes the files under `path` take on their file system, `path` too.
/// Links are not followed. What cannot be read counts as nothing.
pub fn size(path: &Path) -> u64 {
    let mut total = 0;
    let mut todo = vec![path.to_path_buf()];
    while let Some(p) = todo.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        total += meta.blocks() * 512;
        if meta.is_dir()
            && let Ok(entries) = std::fs::read_dir(&p)
        {
            todo.extend(entries.flatten().map(|e| e.path()));
        }
    }
    total
}

/// One reading of `/tmp` and of the sessions' scratch, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    pub tmp: u64,
    pub scratch: u64,
}

impl Reading {
    /// Reads `tmp` and the scratch under `root`.
    pub fn take(tmp: &Path, root: &Path) -> Reading {
        Reading {
            tmp: size(tmp),
            scratch: size(root),
        }
    }
}

/// Says when `/tmp` passes [`TMP_WARN`] and when it is back under it, once
/// each way, so a chat is not told the same each time it is read.
#[derive(Debug, Default)]
pub struct Watch {
    over: bool,
}

impl Watch {
    /// What to say of `r`, if anything. Pure.
    pub fn on(&mut self, r: Reading) -> Option<String> {
        let over = r.tmp >= TMP_WARN;
        if over == self.over {
            return None;
        }
        self.over = over;
        Some(if over {
            format!(
                "The workshop's /tmp holds {}, and it counts against the container's memory: \
                 at the limit the service is killed. Put scratch under $TMPDIR ({} on disk now), \
                 and remove what /tmp holds that is no longer needed.",
                human(r.tmp),
                human(r.scratch)
            )
        } else {
            format!(
                "The workshop's /tmp is back to {}. Scratch on disk holds {}.",
                human(r.tmp),
                human(r.scratch)
            )
        })
    }
}

/// `n` bytes for a person: MB under a gigabyte, GB from there.
pub fn human(n: u64) -> String {
    const MB: u64 = 1_000_000;
    const GB: u64 = 1_000_000_000;
    if n >= GB {
        format!("{}.{} GB", n / GB, n % GB / (GB / 10))
    } else {
        format!("{} MB", n.div_ceil(MB))
    }
}
