//! The fake host, `testing::fake_host` on provision's `Runner`, whose
//! GitHub is an address nothing listens on, as provision's tests/it/common
//! has it. `Runner` is provision's trait, which testing cannot name.

#![allow(dead_code)]

use std::io;
use std::ops::Deref;
use std::time::Duration;

use provision::backend::Output;
use provision::create::Runner;
use testing::fake_host::{self, Reply};

/// The start of every token tehas's fake `World` mints for the App.
pub const MINTED: &str = "minted-";

/// The fake host.
#[derive(Default)]
pub struct Host(fake_host::Host);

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
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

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
        "http://127.0.0.1:9".to_owned()
    }
}

pub mod fake;
pub use fake::Fake;
