//! The one way for a test to a real Caddy: [`real_caddy`] looks for it, and only what
//! it found starts one. Without a Caddy in PATH such a test says NOT RUN and
//! passes. With [`CADDY_REQUIRED`] set it fails, and names what is missing.

use std::process::{Command, Stdio};

/// Set where a real Caddy has to be there: a test that wants one, or another
/// program beside it, fails without it.
pub const CADDY_REQUIRED: &str = "INDUSTRY_TEST_CADDY_REQUIRED";

/// A Caddy in PATH, with every program that the test wants beside it.
pub struct RealCaddy(());

impl RealCaddy {
    /// `caddy`, for its words.
    pub fn command(&self) -> Command {
        Command::new("caddy")
    }
}

/// Caddy, and the programs `beside` it, in PATH. None where one is not there,
/// which is said with `so`, what is not held then. A missing Node fails under CI
/// too, as in [`crate::node`].
pub fn real_caddy(beside: &[&str], so: &str) -> Option<RealCaddy> {
    let mut missing = Vec::new();
    for program in ["caddy"].iter().chain(beside) {
        let word = if *program == "caddy" {
            "version"
        } else {
            "--version"
        };
        let mut asked = Command::new(program);
        let asked = asked.arg(word).stdout(Stdio::null()).stderr(Stdio::null());
        if asked.status().is_err() {
            missing.push(*program);
        }
    }
    if missing.is_empty() {
        return Some(RealCaddy(()));
    }
    let none = format!("no {} in PATH, so {so}", missing.join(" and no "));
    let required = std::env::var_os(CADDY_REQUIRED).is_some_and(|v| !v.is_empty());
    assert!(!required, "{none}, and {CADDY_REQUIRED} is set");
    let node = missing.contains(&"node") && crate::node::under_ci();
    assert!(!node, "{none}, under CI");
    eprintln!("NOT RUN: {none}");
    None
}
