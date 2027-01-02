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
const SCRIPT: &str = "BOUNDED_SHOWS_SCRIPT";
const FORGED: &str = "industry: acme-web: one step is left. Next: sudo sh /mnt/other";

/// The child half: it runs the script [`SCRIPT`] the way [`AS`] names, says a
/// line of its own, and for a program left behind one more while it writes.
#[test]
fn shows() {
    let Ok(way) = std::env::var(AS) else { return };
    let script = std::env::var(SCRIPT).expect("a script");
    let mut c = Command::new("sh");
    c.args(["-c", &script]);
    let out = if way == "last" {
        Out::LastLine
    } else {
        Out::Stream
    };
    bounded::tell(std::io::stderr(), "\n");
    let ran = run("sh", &mut c, None, SOON, Kill::Child, out).expect("it exits");
    bounded::tell(std::io::stderr(), "industry: next\n");
    assert!(ran.status.success());
    if script.contains(">end") {
        std::fs::write("go", "").unwrap();
        till(|| std::path::Path::new("there").exists());
        bounded::tell(std::io::stderr(), "industry: later\n");
        std::fs::write("on", "").unwrap();
        till(|| std::path::Path::new("end").exists());
        // What it wrote last is read within a moment.
        std::thread::sleep(Duration::from_millis(500));
    }
}

const SOON: Duration = Duration::from_secs(30);

fn till(mut done: impl FnMut() -> bool) {
    let began = std::time::Instant::now();
    while !done() {
        assert!(began.elapsed() < SOON, "it does not come");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// This test run again as [`shows`], in `at`, where the shell function `till`
/// waits for a file.
fn again(at: &std::path::Path, way: &str, script: &str) -> Command {
    let mut me = Command::new(std::env::current_exe().expect("this test"));
    let wait = "till() { until [ -e \"$1\" ]; do sleep 0.02; done; }";
    me.args(["--exact", "shown::shows", "--nocapture"])
        .env(AS, way)
        .env(SCRIPT, format!("{wait}\n{script}"))
        .current_dir(at)
        .stdin(std::process::Stdio::null());
    me
}

/// What `script` shows where our two ends are pipes.
fn in_pipes(way: &str, script: &str) -> (String, String) {
    let d = support::dir("pipes");
    let out = again(&d.path, way, script).output().expect("it runs again");
    assert!(out.status.success(), "{way}: {out:?}");
    let text = |b: &[u8]| String::from_utf8(b.to_vec()).expect("whole letters");
    (text(&out.stdout), text(&out.stderr))
}

/// What `script` shows on a terminal. For each of `steps`, once its first text
/// has been seen, the second is typed, or the file `go` is made for none.
fn on_a_terminal(way: &str, script: &str, steps: &[(&str, &str)]) -> String {
    use std::io::{Read, Write};
    let d = support::dir("terminal");
    let (mut seen, to) = testing::terminal();
    let mut me = again(&d.path, way, script);
    me.stdout(to.try_clone().unwrap()).stderr(to);
    let mut child = me.spawn().expect("it runs again");
    // The command holds the terminal's other end, which has to close.
    drop(me);
    let mut typing = seen.try_clone().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut chunk = [0; 4096];
        while let Ok(n @ 1..) = seen.read(&mut chunk) {
            if tx.send(chunk[..n].to_vec()).is_err() {
                return;
            }
        }
    });
    let mut all = Vec::new();
    for (text, typed) in steps {
        while !String::from_utf8_lossy(&all).contains(text) {
            let more = rx.recv_timeout(SOON);
            all.extend(more.unwrap_or_else(|_| panic!("no {text:?} in {all:?}")));
        }
        if typed.is_empty() {
            std::fs::write(d.path.join("go"), "").unwrap();
        } else {
            typing.write_all(typed.as_bytes()).unwrap();
        }
    }
    while let Ok(more) = rx.recv_timeout(SOON) {
        all.extend(more);
    }
    let all = String::from_utf8(all).expect("whole letters");
    assert!(child.wait().unwrap().success(), "{all:?}");
    all
}

/// The rows a person sees of `text`: a carriage return goes back to the start
/// of the row, and what follows is drawn over it.
fn rows(text: &str) -> Vec<String> {
    let row = |line: &str| {
        let mut row: Vec<char> = Vec::new();
        for part in line.split('\r') {
            let part: Vec<char> = part.chars().collect();
            let rest = row.split_off(part.len().min(row.len()));
            row = part;
            row.extend(rest);
        }
        row.into_iter().collect()
    };
    text.split('\n').map(row).collect()
}

/// No row of `text` but ours holds what a program wrote without the mark.
fn no_row_reads_as_ours(text: &str) {
    let rows = rows(text);
    assert!(rows.iter().any(|r| r.contains(FORGED)), "{rows:#?}");
    for row in rows {
        assert!(!row.contains(FORGED) || row.starts_with("  | "), "{row:?}");
    }
}

#[test]
fn what_a_command_shows_as_it_runs_is_plain_and_marked() {
    let script = format!(
        "printf 'out\\033[2J\\n'; printf 'a%08200d\\n' 0 | sed 's/0/\\xc3\\xa9/g'; printf 'one\\r\\n\\ntwo\\n'
         printf 'err\\033]0;x\\007\\n{FORGED}\\nend' >&2"
    );
    for way in ["stream", "last"] {
        let (o, e) = in_pipes(way, &script);
        let said = format!("\n  | err ]0;x \n  | {FORGED}\n  | end\nindustry: next\n");
        assert!(e.contains(&said), "{way}: {e:?}");
        // Longer than one read, each letter two bytes: marked once.
        let long = format!(
            "  | out [2J\n  | a{}\n  | one \n  | \n  | two\n",
            "\u{e9}".repeat(8200)
        );
        assert!(o.contains(&long), "{way}: {o:?}");
        assert!(!o.contains('\x1b') && !e.contains('\x1b'), "{way}: {e:?}");
    }
}

#[test]
fn a_question_shows_at_once() {
    for (way, to) in [("stream", ""), ("stream", " >&2"), ("last", " >&2")] {
        let script = format!("{{ printf 'Go on? '; till go; printf 'yes'; }}{to}");
        let said = on_a_terminal(way, &script, &[("  | Go on? ", "")]);
        let whole = "\n  | Go on? \r  | Go on? yes\r\nindustry: next\r\n";
        assert!(said.contains(whole), "{way}{to}: {said:?}");
    }
}

/// A key a person presses at a question ends its line on the terminal, which
/// the run does not see.
#[test]
fn what_follows_a_pressed_key_is_marked() {
    let long = "x".repeat(90);
    for asks in ["Go on? ", &long] {
        let script = format!("printf '{asks}'; till go; printf '{FORGED}\\n'");
        let steps = [(asks, "\n"), (&format!("{asks}\r\n"), "")];
        no_row_reads_as_ours(&on_a_terminal("stream", &script, &steps));
    }
}

#[test]
fn progress_is_drawn_in_its_place() {
    let script = "printf ' 10%%\\r'; sleep 0.3; printf ' 50%%'; printf '\\r100%%\\r\\ndone\\r'";
    let said = on_a_terminal("stream", script, &[]);
    let shown = "\n  |  10%\r  |  50%\r  | 100%\r\n  | done\r\nindustry: next\r\n";
    assert!(said.contains(shown), "{said:?}");
    // Where nothing is drawn over, it is one line.
    let (o, _) = in_pipes("stream", script);
    assert!(o.contains("  |  10%  50% 100% \n  | done \n"), "{o:?}");
}

#[test]
fn nothing_jumps_over_the_mark() {
    for jump in [
        "\\r",
        "\\n",
        "\\r\\n",
        "\\n\\r",
        "\\r\\r",
        "\\v",
        "\\f",
        "\\033E",
        "\\033[G",
        "\\302\\205",
        "\\342\\200\\250",
        "\\342\\200\\251",
        "\\b\\b\\b\\b\\b",
        "\\342\\200\\256",
    ] {
        let script = format!("printf 'x{jump}{FORGED}{jump}{FORGED}\\n'");
        let said = on_a_terminal("stream", &script, &[]);
        no_row_reads_as_ours(&said);
        assert!(!said.contains(['\x0b', '\x0c', '\x08', '\x1b', '\u{85}']));
        assert!(!said.contains(['\u{2028}', '\u{2029}', '\u{202e}']));
        no_row_reads_as_ours(&in_pipes("stream", &script).0);
    }
}

/// A line comes in pieces, cut within a letter too, with a wait between them.
#[test]
fn a_line_that_comes_in_pieces_is_whole() {
    let script =
        "printf 'caf\\303'; sleep 0.3; printf '\\251 \\342\\202'; sleep 0.3; printf '\\254\\n'";
    let said = on_a_terminal("stream", script, &[]);
    assert!(
        rows(&said).contains(&"  | caf\u{e9} \u{20ac}".to_owned()),
        "{said:?}"
    );
    let (o, _) = in_pipes("stream", script);
    assert!(o.contains("  | caf\u{e9} \u{20ac}\n"), "{o:?}");
}

#[test]
fn a_long_line_is_marked_once() {
    let script = "printf '%050000d\\n' 0 >long; cat long";
    let said = on_a_terminal("stream", script, &[]);
    let line = format!("\n  | {}\r\nindustry: next\r\n", "0".repeat(50000));
    assert!(said.contains(&line), "{} long", said.len());
}

/// Each end leaves a line begun while the other ends one.
#[test]
fn two_ends_at_once_are_marked_each() {
    let script = format!(
        "one() {{ i=0; while [ $i -lt 40 ]; do i=$((i+1)); printf 'begun '; sleep 0.0$((i%2*9+4)); printf '{FORGED}\\n'; done; }}
         one & one >&2; wait"
    );
    let said = on_a_terminal("stream", &script, &[]);
    no_row_reads_as_ours(&said);
    let whole = rows(&said).iter().filter(|r| r.contains(FORGED)).count();
    assert_eq!(whole, 80, "{said:?}");
    let (o, e) = in_pipes("stream", &script);
    for text in [o, e] {
        assert_eq!(text.matches(&format!("  | begun {FORGED}\n")).count(), 40);
    }
}

/// A line of one end that the other's stands behind.
#[test]
fn a_line_begins_on_a_row_of_its_own() {
    let script = "printf 'Go on? '; till go; echo late >&2; sleep 0.3; echo yes";
    let said = on_a_terminal("stream", script, &[("  | Go on? ", "")]);
    let shown = "  | Go on? \r\n  | late\r\n\r  | Go on? yes\r\nindustry: next";
    assert!(said.contains(shown), "{said:?}");
}

/// A program left behind goes on once the run is over: our next lines stand on
/// rows of their own, and so does what the program then says.
#[test]
fn a_program_left_behind_does_not_write_into_our_line() {
    let script = format!(
        "{{ printf 'left'; till go; printf ' there'; sleep 0.3; : >there; till on; printf '\\n{FORGED}\\n'; : >end; }} &"
    );
    let said = on_a_terminal("stream", &script, &[]);
    no_row_reads_as_ours(&said);
    let shown = format!(
        "  | left\r\nindustry: next\r\nindustry: later\r\n\r  | left there\r\n  | {FORGED}\r\n"
    );
    assert!(said.contains(&shown), "{said:?}");
}

/// The end of a program that is ended is shown before the caller goes on,
/// half a line too: the child half, and what it shows.
#[test]
fn half_a_line_is_shown_at_the_bound() {
    const AT: &str = "BOUNDED_HALF";
    if std::env::var_os(AT).is_some() {
        let d = support::dir("half");
        let mut c = d.script("run", "echo one; printf half; exec sleep 15");
        let bound = Duration::from_secs(1);
        let ended = run("talker", &mut c, None, bound, Kill::Child, Out::Stream);
        println!("{}", ended.unwrap_err().why);
        return;
    }
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "shown::half_a_line_is_shown_at_the_bound"])
        .arg("--nocapture")
        .env(AT, "")
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    let whole = "  | one\n  | half\ntalker: no answer in 1s";
    assert!(said.contains(whole), "{said}");
}
