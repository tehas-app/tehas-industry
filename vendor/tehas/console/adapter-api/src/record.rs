//! The record of served calls: one tab-separated line per answered call:
//! time, port, method, caller, outcome, requests. Past five megabytes
//! the file turns over once, becoming `.1` of its name; the reader reads both.
//!
//! A child host fences itself before it serves a call, and the fence
//! lets it open nothing by path outside its own folders. So the child
//! opens the record with [`hold`] before its fence, and every line it
//! writes goes to that one open file. A held record never turns over:
//! the fence refuses the rename, and the open file would go on writing
//! to the turned file anyway. A child lives for one command, so its
//! lines are few; the next writer that is not fenced turns the file over.

use std::{
    fs::{self, File, OpenOptions},
    io::Write as _,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

/// The live run script's word naming the file; unset or empty is the record off.
pub const LIVE_CALLS: &str = "TEHAS_LIVE_CALLS";
const MAX_BYTES: u64 = 5 * 1024 * 1024;

/// The record this process opened with [`hold`]: once held, every
/// connection writes there and none opens the file by path.
static HELD: OnceLock<Option<Live>> = OnceLock::new();

fn plain(word: &str) -> bool {
    let ok = |b: u8| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.');
    !word.is_empty() && word.len() <= 48 && word.bytes().all(ok)
}

/// The record's file, opened to append, the host's own alone. A
/// symbolic link at its name is refused, never followed: the record is
/// written where the word names it and nowhere else.
fn open(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(path)
}

/// The record of one host, when the word has it on.
#[derive(Clone)]
pub struct Live {
    pub(crate) path: PathBuf,
    /// The file [`hold`] opened, which every line goes to.
    pub(crate) held: Option<Arc<File>>,
}

/// Open the record the word names now, for the rest of this process:
/// what a child does before its fence goes up. No word opens nothing
/// and changes nothing. Err names why the file did not open; the
/// record is then off for this process, so no call tries again.
pub fn hold() -> Result<(), String> {
    let Some(word) = std::env::var_os(LIVE_CALLS).filter(|w| !w.is_empty()) else {
        return Ok(());
    };
    let path = PathBuf::from(word);
    let (live, said) = match open(&path) {
        Ok(file) => (
            Some(Live {
                path,
                held: Some(Arc::new(file)),
            }),
            Ok(()),
        ),
        Err(why) => (None, Err(format!("the record could not be opened: {why}"))),
    };
    let _ = HELD.set(live);
    said
}

impl Live {
    /// The record the word gives: None where it is unset or empty. A
    /// process that held its record gets that one, or None where it
    /// did not open.
    pub fn opened() -> Option<Live> {
        if let Some(held) = HELD.get() {
            return held.clone();
        }
        let word = std::env::var_os(LIVE_CALLS).filter(|w| !w.is_empty())?;
        Some(Live {
            path: PathBuf::from(word),
            held: None,
        })
    }

    /// Append one answered call's line, the words being port, method,
    /// caller and outcome: a word off the shape keeps the line out, and
    /// a line that cannot be written says one warning and never fails
    /// the call it rode.
    pub fn line(&self, time: i64, words: [&str; 4], requests: u32) {
        let [port, method, caller, outcome] = words;
        if !(plain(port) && plain(method) && plain(caller) && plain(outcome)) {
            eprintln!("live-calls: a word of the line stands off its shape: {method}");
            return;
        }
        let line = format!("{time}\t{port}\t{method}\t{caller}\t{outcome}\t{requests}\n");
        let wrote = match &self.held {
            // One write of the whole line: the threads of a child share the file.
            Some(file) => (&**file).write_all(line.as_bytes()),
            None => {
                if fs::metadata(&self.path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
                    let _ = fs::rename(&self.path, format!("{}.1", self.path.display()));
                }
                match open(&self.path) {
                    Ok(mut file) => file.write_all(line.as_bytes()),
                    Err(why) => {
                        eprintln!("live-calls: the record could not be opened: {why}");
                        return;
                    }
                }
            }
        };
        if let Err(why) = wrote {
            eprintln!("live-calls: the record could not be written: {why}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A symbolic link at the record's name is refused, on the road a
    /// held record opens by and on the road a line opens by: the file
    /// it points at is never written.
    #[test]
    fn a_record_named_by_a_link_is_refused() {
        let dir = std::env::temp_dir().join(format!("rec-link-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("a directory");
        let target = dir.join("elsewhere");
        fs::write(&target, "").expect("the target");
        let link = dir.join("calls.tsv");
        std::os::unix::fs::symlink(&target, &link).expect("the link");
        let refused = open(&link).expect_err("a link is refused");
        assert_eq!(
            refused.raw_os_error(),
            Some(rustix::io::Errno::LOOP.raw_os_error())
        );
        Live {
            path: link.clone(),
            held: None,
        }
        .line(1, ["code-host", "recent-releases", "console", "ok"], 1);
        assert_eq!(fs::read_to_string(&target).expect("the target"), "");
        assert!(fs::symlink_metadata(&link).expect("the link").is_symlink());
        let _ = fs::remove_dir_all(&dir);
    }
}
