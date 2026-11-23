//! The fake host, `testing::fake_host` on provision's `Runner` with
//! `testing::fake_github_app` as its GitHub. industry's tests/it/common has
//! the same, with the host's prompt beside it.

#![allow(dead_code)]

use std::io;
use std::ops::Deref;
use std::time::Duration;

use provision::backend::Output;
use provision::create::Runner;
pub use testing::fake_github_app::{GitHub, MINTED};
use testing::fake_host::{self, Reply};

/// The example tree, loaded. It has no `[engineer]`, `[fleet]` or `[obeya]`,
/// fields only the loader sets, and stops here if it gains one; a test sets
/// the public fields it needs.
pub fn loaded() -> settings::Settings {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let s = settings::load(&root).unwrap();
    assert!(!s.engineer_on() && !s.obeya_on());
    assert!(settings::view::fleet::Fleet::of(&s).is_err());
    s
}

/// The fake host, with a fake GitHub its runner asks.
#[derive(Default)]
pub struct Host(fake_host::Host, pub GitHub);

impl Deref for Host {
    type Target = fake_host::Host;

    fn deref(&self) -> &fake_host::Host {
        &self.0
    }
}

fn out(reply: Reply) -> io::Result<Output> {
    Ok(Output {
        status: Some(reply.status),
        stderr: if reply.ok() {
            String::new()
        } else {
            "failed".to_owned()
        },
        stdout: reply.stdout,
    })
}

impl Runner for Host {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        out(self.call(program, args))
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        out(self.call_within(program, args, bound))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        out(self.call(program, args))
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        out(self.call_input(program, args, stdin))
    }

    fn github_api(&self) -> String {
        self.1.url()
    }
}
