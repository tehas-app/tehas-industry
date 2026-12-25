//! What a run shows on the terminal as it comes: [`bounded::Out::Stream`] and
//! [`bounded::Out::LastLine`], read from this test run again as a child.

use std::process::Command;
use std::time::Duration;

use bounded::{Kill, Out, entry, plain, run};

use super::support;

#[test]
fn a_terminal_is_shown_no_control_character() {
    let said = "a\x1b[2Jb\x07\x7f\u{9b}c\td\r\ne\n";
    assert_eq!(plain(said), "a [2Jb   c\td \ne\n");
    assert_eq!(plain("\u{2713} caf\u{e9}"), "\u{2713} caf\u{e9}");
}

/// Only an entry of ours begins at the start of a line.
#[test]
fn a_further_line_of_an_entry_is_set_in() {
    assert_eq!(
        entry("one\n\x1b[1mtwo\nthree\n"),
        "one\n     [1mtwo\n    three"
    );
    assert_eq!(entry("one"), "one");
}

/// A program goes on printing on both ends, more than a pipe holds, after the
/// terminal it is shown on has gone, and still ends as done: the terminal is
/// not its own. This test runs itself on a terminal that it then takes away.
#[test]
fn a_program_outlives_the_terminal_it_is_shown_on() {
    const AT: &str = "BOUNDED_OUTLIVES";
    if let Some(at) = std::env::var_os(AT) {
        let at = std::path::PathBuf::from(at);
        let mut ended = Vec::new();
        for out in [Out::Stream, Out::LastLine] {
            let mut c = Command::new("sh");
            c.current_dir(&at).args([
                "-c",
                "until [ -e gone ]; do sleep 0.05; done; i=0; while [ $i -lt 9000 ]; do i=$((i+1)); echo out $i || exit 9; echo err $i >&2 || exit 9; done",
            ]);
            let ran = run(
                "printer",
                &mut c,
                None,
                Duration::from_secs(30),
                Kill::Child,
                out,
            );
            ended.push(ran.map(|r| (r.status.code(), r.last_line)));
        }
        bounded::tell(std::io::stderr(), "told");
        std::fs::write(at.join("ended"), format!("{ended:?}")).unwrap();
        return;
    }
    let d = support::dir("outlives");
    let (mut seen, to) = testing::terminal();
    let mut me = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "shown::a_program_outlives_the_terminal_it_is_shown_on",
        ])
        .arg("--nocapture")
        .env(AT, &d.path)
        .stdin(std::process::Stdio::null())
        .stdout(to.try_clone().unwrap())
        .stderr(to)
        .spawn()
        .unwrap();
    std::io::Read::read_exact(&mut seen, &mut [0]).expect("it shows something");
    drop(seen);
    std::fs::write(d.path.join("gone"), "").unwrap();
    // How the test's own frame ends without its terminal is not asked.
    let _ = me.wait().unwrap();
    let ended = std::fs::read_to_string(d.path.join("ended")).unwrap();
    assert_eq!(
        ended,
        "[Ok((Some(0), None)), Ok((Some(0), Some(\"err 9000\")))]"
    );
}

const AS: &str = "BOUNDED_SHOWS";

/// The child half: it runs one command the way [`AS`] names.
#[test]
fn shows() {
    let Ok(way) = std::env::var(AS) else { return };
    let d = support::dir("shows");
    let mut c = d.script(
        "run",
        "printf 'out\\033[2J\\n'; printf 'a%08200d\\n' 0 | sed 's/0/\\xc3\\xa9/g'; printf 'err\\033]0;x\\007\\nend' >&2",
    );
    let out = if way == "last" {
        Out::LastLine
    } else {
        Out::Stream
    };
    let ran = run(
        "shower",
        &mut c,
        None,
        Duration::from_secs(10),
        Kill::Child,
        out,
    );
    assert!(ran.expect("it exits").status.success());
}

#[test]
fn what_a_command_shows_as_it_runs_is_plain() {
    for way in ["stream", "last"] {
        let me = std::env::current_exe().expect("this test");
        let out = Command::new(me)
            .args(["--exact", "shown::shows", "--nocapture"])
            .env(AS, way)
            .output()
            .expect("this test runs again");
        assert!(out.status.success(), "{way}: {out:?}");
        let (o, e) = (
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        assert!(e.contains("err ]0;x \nend\n"), "{way}: {e:?}");
        if way == "stream" {
            assert!(o.contains("out [2J\n"), "{o:?}");
            // Longer than what is held of a line, each letter two bytes.
            let long = format!("\na{}\n", "\u{e9}".repeat(8200));
            assert!(o.contains(&long), "a letter is cut in two");
            assert!(!o.contains('\x1b'), "{o:?}");
        }
        assert!(!e.contains('\x1b'), "{way}: {e:?}");
    }
}
