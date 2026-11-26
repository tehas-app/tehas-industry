//! The fake host, `testing::fake_host` on provision's `Runner`, whose
//! GitHub is an address nothing listens on, so no test reaches the real
//! one. A test that reads GitHub gives its runner tehas's fake site over a
//! `World` (`Runner::code_host_site`).

#![allow(dead_code)]

use std::io;
use std::ops::Deref;
use std::time::Duration;

use provision::backend::Output;
use provision::create::Runner;
use testing::fake_host::{self, Reply};

/// The example tree, loaded. It has no `[fleet]` or `[obeya]`,
/// fields only the loader sets, and stops here if it gains one; a test sets
/// the public fields it needs.
pub fn loaded() -> settings::Settings {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let s = settings::load(&root).unwrap();
    assert!(!s.obeya_on());
    assert!(settings::view::fleet::Fleet::of(&s).is_err());
    s
}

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

/// The host command a step runs.
pub fn step_line(s: &provision::create::Step) -> &provision::create::HostLine {
    s.line().expect("a step on the host")
}

/// The command line a step runs, as its runner is asked it: a step on the
/// host as it is, a step on a machine as the machine port writes it. Its
/// `unless` is not asked.
pub fn line_of(s: &provision::create::Step) -> String {
    let (program, args) = argv_of(s);
    format!("{program} {}", args.join(" "))
}

/// [`line_of`], as the program and its arguments.
pub fn argv_of(s: &provision::create::Step) -> (String, Vec<String>) {
    let host = ran(s);
    host.argvs.borrow().last().cloned().expect("a call")
}

/// What a step gives its command on standard input, as text.
pub fn input_of(s: &provision::create::Step) -> Option<String> {
    let host = ran(s);
    host.inputs
        .borrow()
        .last()
        .map(|(_, i)| String::from_utf8_lossy(i).into_owned())
}

/// The host a step ran on, its `unless` not asked.
fn ran(s: &provision::create::Step) -> Host {
    let host = Host::default();
    let step = provision::create::Step {
        unless: None,
        ..s.clone()
    };
    provision::create::run_steps(&host, &[step], &mut |_: &str| {}).expect("the step runs");
    host
}

/// The arguments of [`line_of`].
pub fn args_of(s: &provision::create::Step) -> Vec<String> {
    argv_of(s).1
}
