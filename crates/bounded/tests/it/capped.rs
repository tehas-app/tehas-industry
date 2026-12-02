//! [`bounded::run`] with [`bounded::Out::CaptureUpTo`]: the cap is read
//! as the answer comes, on both ends of the output.

use std::time::{Duration, Instant};

use bounded::{Kill, Out, run};

use super::support;

/// The cap holds the error stream too: a stub that writes past the cap on
/// standard error and then holds its pipe open stands for a guest whose
/// error never ends. The run ends it at the cap, without waiting out the
/// bound, and keeps one byte past it and nothing more.
#[test]
fn an_error_that_keeps_coming_past_the_cap_is_stopped_at_it() {
    let cap = 4096usize;
    let d = support::dir("errcap");
    let mut c = d.script(
        "run",
        &format!("head -c {} /dev/zero >&2; sleep 30", cap * 4),
    );
    let began = Instant::now();
    let ran = run(
        "talker",
        &mut c,
        None,
        Duration::from_secs(10),
        Kill::Group,
        Out::CaptureUpTo(cap),
    )
    .expect("the cap ends it, not the bound");
    assert_eq!(
        ran.stderr.len(),
        cap + 1,
        "the cap must keep exactly a byte past it on the error end, nothing more"
    );
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "the run waited out the bound instead of stopping the error at the cap"
    );
}
