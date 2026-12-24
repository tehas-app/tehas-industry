//! The program as industry's release builds it, run on its own compiled socket
//! path: a sandbox puts a made-up workshop there.
//!
//! It needs bwrap and user namespaces. Where the machine has neither, the test
//! says loudly that it was skipped; `MW_REQUIRE_SANDBOX=1` makes that a failure.

use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Output};

const PROGRAM: &str = env!("CARGO_BIN_EXE_industry-interface");

/// `program` with `run` as its `/run/industry`, ended after 30 seconds.
fn in_sandbox(run: &Path, program: &str) -> std::io::Result<Output> {
    Command::new("timeout")
        .args(["-k", "5", "30", "bwrap", "--die-with-parent"])
        .args(["--unshare-user", "--dev-bind", "/", "/", "--tmpfs", "/run"])
        .arg("--bind")
        .arg(run)
        .args(["/run/industry", program])
        .output()
}

/// A workshop of another release: the program ends with 78, which its unit
/// takes as final, and says why.
#[test]
fn a_workshop_of_another_release_ends_the_program_with_78() {
    // A socket's path has room for some hundred bytes, so the name is short.
    let run = testing::TestDir::new("ui");
    let can = in_sandbox(&run, "true");
    if !can.as_ref().is_ok_and(|out| out.status.success()) {
        assert!(
            std::env::var("MW_REQUIRE_SANDBOX").as_deref() != Ok("1"),
            "MW_REQUIRE_SANDBOX=1 and this machine has no sandbox: {can:?}"
        );
        let _ = writeln!(
            std::io::stderr().lock(),
            "\n*** SKIPPED: no sandbox here, so the program's exit code was not checked: {can:?} ***\n"
        );
        return;
    }
    let workshop = UnixListener::bind(run.join("ui.sock")).unwrap();
    std::thread::spawn(move || {
        for asked in workshop.incoming() {
            let mut asked = asked.unwrap();
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") && asked.read(&mut byte).unwrap() == 1 {
                head.push(byte[0]);
            }
            let hello = r#"{"interface":"v0.0.1","api":1}"#;
            write!(
                asked,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{hello}",
                hello.len()
            )
            .unwrap();
        }
    });
    let out = in_sandbox(&run, PROGRAM).unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{said}");
    assert!(said.contains("hello says v0.0.1"), "{said}");
}
