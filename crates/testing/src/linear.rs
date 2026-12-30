//! Whether a reading of a line takes time near the line's length.
//!
//! It goes by the processor time of the thread that reads, never by the clock on the wall:
//! a machine that gets busy between two readings makes the second one wait, and a wait is
//! no slow reading.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use nix::time::{ClockId, clock_gettime};

/// How many times as long as the short line the long one is.
const LONGER: usize = 16;
/// How many times the processor time of the short line the long one may take. A reading
/// near linear takes about 16 times as much; one that reads the rest of the line again
/// from each place takes about 256 times as much.
const SLOWER: u32 = 48;
/// Beyond that, for a short line that is read in next to no time.
const ROOM: Duration = Duration::from_millis(100);
/// How long a reading may take by the clock on the wall. It ends one that hangs and says
/// nothing of its speed, so it is far longer than a busy machine needs.
const HANGS: Duration = Duration::from_secs(300);

/// The processor time that this thread has used.
fn used() -> Duration {
    let clock = ClockId::CLOCK_THREAD_CPUTIME_ID;
    clock_gettime(clock).expect("the thread's clock").into()
}

/// The processor time that `read` takes for `line`, on a thread of its own.
fn time_of(label: &str, line: String, read: fn(&str)) -> Duration {
    let (tx, rx) = mpsc::channel();
    let len = line.len();
    thread::spawn(move || {
        let began = used();
        read(&line);
        let _ = tx.send(used() - began);
    });
    match rx.recv_timeout(HANGS) {
        Ok(took) => took,
        Err(e) => panic!("{label}: the reading of {len} bytes did not end: {e}"),
    }
}

/// `read` takes the line that `line` makes `len` long in at most [`SLOWER`] times the
/// processor time that it takes for the one it makes a sixteenth as long, and [`ROOM`].
///
/// # Panics
///
/// When it takes more, or does not end.
pub fn near_linear(label: &str, len: usize, mut line: impl FnMut(usize) -> String, read: fn(&str)) {
    let short = time_of(label, line(len / LONGER), read);
    let bound = short * SLOWER + ROOM;
    let long = time_of(label, line(len), read);
    assert!(
        long <= bound,
        "{label}: {len} bytes took {long:?} of processor time, over {bound:?}; a sixteenth of \
         them took {short:?}"
    );
}

#[cfg(test)]
mod tests {
    use std::hint::black_box;

    use super::*;

    const LEN: usize = 16 * 1024;

    fn line(n: usize) -> String {
        "a".repeat(n)
    }

    fn once(line: &str) {
        for b in line.bytes() {
            black_box(b);
        }
    }

    /// The reading of the long line waits, as on a machine that has got busy since the
    /// short one was read.
    #[test]
    fn a_reading_that_waits_is_not_slow() {
        near_linear("waits", LEN, line, |line| {
            once(line);
            if line.len() == LEN {
                thread::sleep(Duration::from_secs(1));
            }
        });
    }

    #[test]
    #[should_panic(expected = "of processor time, over")]
    fn a_reading_again_from_each_place_is_slow() {
        near_linear("again", LEN, line, |line| {
            (0..line.len()).for_each(|at| once(&line[at..]));
        });
    }

    #[test]
    #[should_panic(expected = "did not end")]
    fn a_reading_that_gives_nothing_did_not_end() {
        near_linear("panics", LEN, line, |_| panic!("no reading"));
    }
}
