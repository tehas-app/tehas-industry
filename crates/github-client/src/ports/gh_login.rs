//! The operator's own credential, as `gh` holds it on this machine (I4
//! slice 16, from millwright's `Gh`, which slice 12 left asking it): the
//! token comes back on `gh auth token`'s stdout, never through a command
//! line, and is kept for the value's life. `GhLogin::site` builds slice
//! 12's `operator_site` of a project on it, on an API root that is
//! `https://`, or plain HTTP to this machine for a test's stand-in, so the
//! token never travels in clear to another host.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tehas_ports::{Secret, Site};

use super::site::operator_site;

/// How long `gh auth token` may take to answer.
pub(crate) const GH_BOUND: Duration = Duration::from_secs(30);

/// The stderr lines a failed `gh auth token` keeps. gh prints the cause
/// last, after any lines of context.
const CAUSE_LINES: usize = 3;

/// How often a running `gh` is looked at for its end.
const POLL: Duration = Duration::from_millis(10);

/// The login `gh` has on this machine, asked of `program` once, when a
/// site is first built on it, and kept.
pub struct GhLogin {
    program: PathBuf,
    bound: Duration,
    got: OnceLock<Result<String, String>>,
}

impl Default for GhLogin {
    fn default() -> Self {
        GhLogin::new()
    }
}

impl GhLogin {
    /// The `gh` on PATH, within [`GH_BOUND`].
    pub fn new() -> GhLogin {
        GhLogin::with_program("gh", GH_BOUND)
    }

    /// Another `gh`, a test's, within `bound`.
    pub fn with_program(program: impl Into<PathBuf>, bound: Duration) -> GhLogin {
        GhLogin {
            program: program.into(),
            bound,
            got: OnceLock::new(),
        }
    }

    /// The token, asked of `gh` the first time.
    fn token(&self) -> Result<Secret, String> {
        let got = self
            .got
            .get_or_init(|| ask_gh(&self.program, self.bound))
            .clone()?;
        Ok(Secret::new(got))
    }

    /// The operator's site of `repo` (`owner/name`) on `api`, GitHub's own
    /// root when None. A root that is neither `https://` nor plain HTTP to
    /// this machine is refused before `gh` is asked.
    pub fn site(
        &self,
        agent: &'static str,
        repo: &str,
        api: Option<&str>,
    ) -> Result<Arc<dyn Site>, String> {
        let api = api.map(api_root).transpose()?;
        let token = self.token()?;
        operator_site(agent, repo, token, api.as_deref())
    }
}

/// `api` as an API root, with no trailing `/`: `https://`, or plain HTTP
/// to this machine for a test's stand-in. Anything else is refused, so a
/// token never travels in clear to another host.
pub fn api_root(api: &str) -> Result<String, String> {
    let api = api.trim().trim_end_matches('/');
    let refused = || {
        Err(format!(
            "the API root {api:?}: not https:// or http:// to this machine"
        ))
    };
    let (secure, rest) = match (api.strip_prefix("https://"), api.strip_prefix("http://")) {
        (Some(rest), _) => (true, rest),
        (None, Some(rest)) => (false, rest),
        (None, None) => return refused(),
    };
    // The host is read from the authority alone: no user part, which would
    // make `http://localhost:@elsewhere` another host, and nothing a URL
    // ends its authority with before the path.
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.contains(['@', '?', '#', '\\', ' ']) {
        return refused();
    }
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((h, "")) => (h, None),
            Some((h, rest)) => match rest.strip_prefix(':') {
                Some(p) => (h, Some(p)),
                None => return refused(),
            },
            None => return refused(),
        },
        None => match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        },
    };
    let local = matches!(host, "127.0.0.1" | "localhost" | "::1")
        && port.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    if (secure && !host.is_empty()) || local {
        Ok(api.to_owned())
    } else {
        refused()
    }
}

/// `gh`'s configuration with `token`: each file of its `GH_CONFIG_DIR`, by
/// name, with its text. Version 1 tells gh the hosts file is in its current
/// form. Without it gh migrates the file, which needs the account's name,
/// and an App's installation token cannot give it. A token is one word;
/// an empty one, or one with a space, a line break or a byte past ASCII,
/// is refused, since it could add lines to the file.
pub fn gh_files(token: &str) -> Result<[(&'static str, String); 2], String> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("the token is empty or not one word".to_owned());
    }
    Ok([
        ("config.yml", "version: \"1\"\n".to_owned()),
        (
            "hosts.yml",
            format!("github.com:\n    oauth_token: {token}\n    git_protocol: https\n"),
        ),
    ])
}

/// The last `n` non-empty lines of `bytes`, joined on one line.
fn last_lines(bytes: &[u8], n: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines[lines.len().saturating_sub(n)..].join("; ")
}

/// Everything `from` gives, read on a thread of its own so a full pipe
/// never stalls the child.
fn drain(from: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(mut from) = from {
            let _ = from.read_to_end(&mut out);
        }
        out
    })
}

/// The token `gh` has, from `gh auth token`, within `bound`: past it the
/// child is killed and the ask fails.
fn ask_gh(program: &Path, bound: Duration) -> Result<String, String> {
    let name = "gh auth";
    let mut child = Command::new(program)
        .args(["auth", "token"])
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{name}: {e}"))?;
    let (stdout, stderr) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < bound => std::thread::sleep(POLL),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{name}: no answer in {}s", bound.as_secs()));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{name}: {e}"));
            }
        }
    };
    let out = stdout.join().unwrap_or_default();
    let err = stderr.join().unwrap_or_default();
    if !status.success() {
        let status = match status.code() {
            Some(code) => format!("exit {code}"),
            None => "killed".to_owned(),
        };
        let cause = last_lines(&err, CAUSE_LINES);
        return Err(if cause.is_empty() {
            format!("{name}: {status}")
        } else {
            format!("{name}: {status}: {cause}")
        });
    }
    let token = String::from_utf8(out).map_err(|_| format!("{name}: not UTF-8"))?;
    let token = token.trim();
    if token.is_empty() {
        return Err(format!("{name}: no token"));
    }
    Ok(token.to_owned())
}
