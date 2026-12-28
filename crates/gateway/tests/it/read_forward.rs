//! The program's mode `read-forward`, started as its unit starts it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// Stops the program when the test ends, however it ends.
struct Runs(Child);

impl Drop for Runs {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn program(words: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_industry-gateway"));
    command.arg("read-forward").args(words);
    command.stderr(Stdio::piped());
    command
}

/// It says where it listens, reads no setting, and closes a caller that is not
/// the workshop, which nobody at the loopback's first address is here.
#[test]
fn it_starts_with_its_three_words_and_answers_the_workshop_alone() {
    let words = ["--listen", "127.0.0.1:0", "--workshop", "127.0.0.2"];
    let mut runs = Runs(
        program(&[&words[..], &["--factories", "/nowhere"]].concat())
            .spawn()
            .unwrap(),
    );
    let mut log = BufReader::new(runs.0.stderr.take().unwrap());
    let mut line = String::new();
    log.read_line(&mut line).unwrap();
    let at = line
        .trim_end()
        .strip_prefix("read-forward: for 127.0.0.2 on ")
        .unwrap_or_else(|| panic!("{line}"));
    let mut caller = TcpStream::connect(at).unwrap();
    caller
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let _ = caller.write_all(b"hello");
    let mut got = Vec::new();
    // A close with words unread is a reset.
    let ended = caller.read_to_end(&mut got);
    assert!(ended.is_ok() || ended.is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionReset));
    assert_eq!(got, b"");
    line.clear();
    log.read_line(&mut line).unwrap();
    assert_eq!(
        line,
        "read-forward: a caller is not the workshop (1 since the last line of this)\n"
    );
}

#[test]
fn a_wrong_word_is_64_and_an_address_in_use_is_1() {
    let out = program(&["--listen", "127.0.0.1:0"]).output().unwrap();
    assert_eq!(out.status.code(), Some(64));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.starts_with("read-forward: --workshop wants"), "{said}");
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = held.local_addr().unwrap().to_string();
    let words = ["--listen", &at, "--workshop", "127.0.0.2"];
    let out = program(&[&words[..], &["--factories", "/nowhere"]].concat())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains(&format!("cannot listen on {at}")), "{said}");
}
