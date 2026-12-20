//! The record of served calls: one tab-separated line per answered call:
//! time, port, method, caller, outcome, requests. Past five megabytes
//! the file turns over once, becoming `.1` of its name; the reader reads both.

use std::{
    fs::{self, OpenOptions},
    io::Write as _,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
};

/// The live run script's word naming the file; unset or empty is the record off.
pub const LIVE_CALLS: &str = "TEHAS_LIVE_CALLS";
const MAX_BYTES: u64 = 5 * 1024 * 1024;

fn plain(word: &str) -> bool {
    let ok = |b: u8| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.');
    !word.is_empty() && word.len() <= 48 && word.bytes().all(ok)
}

/// The record of one host, when the word has it on.
pub struct Live {
    pub(crate) path: PathBuf,
}

impl Live {
    /// The record the word gives: None where it is unset or empty.
    pub fn opened() -> Option<Live> {
        let word = std::env::var_os(LIVE_CALLS).filter(|w| !w.is_empty())?;
        Some(Live {
            path: PathBuf::from(word),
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
        if fs::metadata(&self.path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
            let _ = fs::rename(&self.path, format!("{}.1", self.path.display()));
        }
        let line = format!("{time}\t{port}\t{method}\t{caller}\t{outcome}\t{requests}");
        let mut opt = OpenOptions::new();
        opt.create(true).append(true).mode(0o600);
        match opt.open(&self.path) {
            Ok(mut file) => {
                if let Err(why) = writeln!(file, "{line}") {
                    eprintln!("live-calls: the record could not be written: {why}");
                }
            }
            Err(why) => eprintln!("live-calls: the record could not be opened: {why}"),
        }
    }
}
