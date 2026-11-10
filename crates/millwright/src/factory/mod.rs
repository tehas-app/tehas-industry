//! `industry-millwright factory`: millwright's verbs against one factory,
//! for `scripts/factory`, which loads the settings (`mw-env.sh`) and hands
//! over. The tehas adapter is here; an adapter of another kind is still a
//! script, `adapters/<name>/factory.sh`, and runs as before.
//!
//! The tehas adapter talks to the factory only as the factory API allows
//! (AGENTS.md rule 1): its own commands as its user over SSH, or its
//! read-only MCP server through `industry-mcp`, and GitHub through `gh`.
//! The reads of the factory's files where the API has no answer yet are
//! marked GAP: each is a thing to propose for the factory API, not a habit
//! to spread.
//!
//! Its settings, beside the common ones `mw-env.sh` checks (the adapter's
//! README has them for a person): with `MW_REACH=ssh` (unset) `MW_SSH_HOST`,
//! `MW_SSH_USER` and optionally `MW_SSH_KEY`, and `MW_ERAS_FILE` for eras
//! (`<ISO time> <image tag>` lines the host has pruned; default
//! `<config>/<factory>.eras`). With `mcp`, `industry-mcp` on PATH,
//! `MW_MCP_URL`, `MW_MCP_KEY_FILE`, `MW_FOLLOW_EVERY` (seconds between
//! follow's polls, 15 unset) and `MW_GATE` for the reads that go through
//! industry's gate. `MW_FACTORY_LOGIN` for stuck, titles, stale and merges.

pub mod read;

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use queue::ticket::label;
use serde_json::Value;

use crate::bounded::{self, Kill};
use crate::github::Gh;
use crate::merge;

/// What `industry-millwright` does after a factory verb: exit, or run one of
/// its own verbs in this process, with `stdin` as its input where given.
pub enum Next {
    Exit(u8),
    Verb {
        args: Vec<String>,
        stdin: Option<String>,
    },
}

pub const USAGE: &str = "usage: MW_FACTORY=<name> scripts/factory <verb> [args]
  status               the factory's state, in its own words, in short
                       lines
  status --json        the same as the factory's whole object, for a
                       field the lines leave out
  status --sweep       the same in words every adapter shares, for
                       scripts/industry, one fact a line:
                         health <pass|warn|fail|stale> [why]
                         free <n>            slots that could start a run
                         queued <n>          approved work that could start
                         stopped <issue> <ISO time of the stop> [refused]
                         disk <mount> <free> <total> <floor>  in bytes
                         disk unknown        the disk could not be read
                         held <note>         a person drained or stopped
                                             it on purpose: since when, by
                                             whom and why
  decisions [n]        its scheduler's last n decisions (start, skip, wait)
  history [issue]      runs that ended, one JSON object a line
  park-evidence <n>    why issue n's last run stopped: the failing checks
  follow               events as they happen, one line each, until killed;
                       with MW_WATCHED set the chat keeps the watch, so it
                       exits 69
  eras                 run outcomes grouped by the agent version in use
  chain <epic>         the epic's parts in order: done, review, running,
                       parked, waits (and on what), can start, not queued;
                       then the head, the parts that run or can start;
                       exit 0 read, 2 GitHub not read, 64 a bad argument
  overlap <issue>      each running cycle, ready issue and open pull
                       request whose paths meet the paths the issue
                       names, one a line:
                         running #<n> <shared paths>
                         ready #<n> <shared paths>
                         pull #<n> <shared paths>
                       exit 0 none, 1 an overlap, 2 GitHub not read,
                       3 the issue names no paths
  takeover <issue> [--ci-red-on <runner>]...
                       from a checkout of MW_REPO, moves a stopped run's
                       finished work to a new branch off the default
                       branch, in a new worktree beside the checkout, runs
                       the test files the failing lines name and
                       scripts/verify.sh --changed with a clean HOME, and
                       prints the worktree, the branch, whether the failure
                       is outside the change and the pull request's text.
                       Pushes nothing, opens nothing. --ci-red-on names a
                       runner CI is red on; it reads no CI itself.
                       exit 0 applied, checks pass, failure outside;
                       1 applied, a check failed or could not run;
                       2 the patch did not apply, nothing kept;
                       3 the cycle still runs, the work could not be read,
                       there is none, or it is already on the default
                       branch, nothing kept;
                       4 the checkout could not take it, nothing of this
                       run kept;
                       5 applied, checks pass, failure not shown outside,
                       or the cycle left a pull request;
                       64 a bad argument; 69 over MCP;
                       78 a setting, or a checkout of another repository
  stuck                the factory's open pull requests that are stopped:
                         stuck #<pr> issue=<n> cap=<cap> draft=<yes|no>
                           since=<ISO time> for=<age> <title>
                         left #<pr> <why its state was not read>
                       with - for what GitHub does not say.
                       exit 0 read, 2 GitHub not read, 78 a setting
  titles               the title prefixes of its pull requests, by the rule
                       in the adapter's README, written only when the
                       factory does not keep them itself:
                         titled #<pr> <title>    written
                         failed #<pr> <why>      not written
                         left #<pr> <why>        state not read, title stays
                         differs #<pr> <title>   the factory's to write
                       exit 0 read, 2 GitHub not read, 3 the factory's
                       features not read, so nothing written, 78 a setting
  stale                the stopped or questioned issues with no open pull
                       request, and the factory's pull requests, that
                       nobody but MW_MILLWRIGHT_LOGIN has touched for
                       MW_STALE_HOURS (12 unset), oldest first:
                         stale issue #<n> last=<ISO> by=<login> for=<age>
                           mw=<ISO|-> <title>
                         stale pull #<n> issue=<n> last=<ISO> by=<login>
                           for=<age> mw=<ISO|-> draft=<yes|no>
                           conflict=<yes|no> also=<n,...|-> takeover=<yes|no>
                           <title>
                       mw=<ISO>: the millwright acted since anyone else
                       touched it. also=: other open pull requests that
                       close the issue. takeover=yes: it conflicts, no
                       refresh is queued and no other pull request closes
                       the issue, so the factory's refresh declined it.
                       exit 0 read, 2 GitHub not read, 78 a setting
  merges               whether the line is blocked on merges, for \"Feed the
                       line\": the factory's open pull requests waiting for a
                       person, and its own pull requests GitHub says it
                       merged within MW_MERGE_HOURS (48 unset):
                         waiting <n> <pr,...|->
                         merged <n> <pr,...|->
                         left <n> <pr,...|->
                         merge #<pr> issue=<n|-> mergeable=<yes|no|unknown>
                           draft=<yes|no> url=<url> <title>
                       The word is the label, never the title, and the time
                       is GitHub's mergedAt, so no cycle outcome is read: a
                       pull request GitHub puts among the merged counts as a
                       merge only on a mergedAt that reads, never as one to
                       do. The merge rows are the waiting ones: what GitHub
                       says merges goes first, then a state it has not
                       computed or a draft, and a conflict last, so the list
                       is the owner's to work down. A pull request whose
                       state was not read is a left line and counts nowhere.
                       exit 0 read, 2 GitHub not read, 78 a setting
  disk [--full]        the disk: free and total per file system, and with
                       --full where the space went
  clean [--dry-run]    one run of the factory's own cleaner, or what it
                       would take
exit: the adapter's; 78 settings missing; 64 an unknown verb; 69 a verb
the adapter cannot reach this factory for (MW_REACH=mcp, no tool yet).
For chain, overlap, stuck, titles, stale and merges, 2 is a read that
failed, with one line on stderr naming the factory or its repository, the
read and why: never take it for \"nothing found\", which exits 0.
The tehas adapter's own exits: 0 done, 1 the host did not answer, 77 the
MCP server refused the request (401, 403, 405, or 502 from its proxy), and
for status the health page did not answer either.";

const VERBS: &[&str] = &[
    "status",
    "decisions",
    "history",
    "park-evidence",
    "follow",
    "eras",
    "chain",
    "overlap",
    "takeover",
    "stuck",
    "titles",
    "stale",
    "merges",
    "disk",
    "clean",
];

/// The probe `disk` sends: its whole text goes over ssh, so nothing need be
/// installed on the machine.
const DISK_PROBE: &str = include_str!("../../../../skills/millwright/adapters/tehas/disk-probe.sh");

/// How long a read the adapter captures may take before it is given up.
const READ_BOUND: Duration = Duration::from_secs(300);

/// The settings `mw-env.sh` loaded, as the process environment holds them.
pub struct Env {
    vars: HashMap<String, String>,
}

impl Env {
    pub fn from_process() -> Env {
        Env {
            vars: std::env::vars().collect(),
        }
    }

    pub fn of(vars: HashMap<String, String>) -> Env {
        Env { vars }
    }

    /// The value, empty when unset.
    fn get(&self, key: &str) -> &str {
        self.vars.get(key).map_or("", String::as_str)
    }

    /// The value, None only when unset.
    fn set(&self, key: &str) -> Option<&str> {
        self.vars.get(key).map(String::as_str)
    }
}

fn exit(code: u8) -> Next {
    Next::Exit(code)
}

fn say(why: impl std::fmt::Display) {
    eprintln!("millwright: {why}");
}

/// A process's exit status as a code to exit with.
fn code_of(status: std::process::ExitStatus) -> u8 {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(c), _) => u8::try_from(c).unwrap_or(1),
        (None, Some(s)) => u8::try_from(128 + s).unwrap_or(1),
        _ => 1,
    }
}

/// What a captured read printed and how it ended.
struct Read {
    code: u8,
    out: String,
}

impl Read {
    fn ok(&self) -> bool {
        self.code == 0
    }
}

/// Runs `cmd` with its output read here. What it says on stderr goes on to
/// ours, unless `quiet`.
fn capture(cmd: &mut Command, input: Option<&[u8]>, quiet: bool) -> Read {
    let name = cmd.get_program().to_string_lossy().into_owned();
    match bounded::run(&name, cmd, input, READ_BOUND, Kill::Child) {
        Ok(ran) => {
            if !quiet {
                let _ = std::io::stderr().write_all(&ran.stderr);
            }
            Read {
                code: code_of(ran.status),
                out: String::from_utf8_lossy(&ran.stdout).into_owned(),
            }
        }
        Err(fail) => {
            if !quiet {
                let _ = std::io::stderr().write_all(&fail.stderr);
                if fail.timed_out {
                    say(&fail.why);
                }
            }
            Read {
                code: if fail.timed_out { 1 } else { 127 },
                out: String::from_utf8_lossy(&fail.stdout).into_owned(),
            }
        }
    }
}

/// Runs `cmd` with our own output, and gives its exit code.
fn inherit(cmd: &mut Command) -> u8 {
    match cmd.status() {
        Ok(s) => code_of(s),
        Err(e) => {
            say(format!("{}: {e}", cmd.get_program().to_string_lossy()));
            127
        }
    }
}

fn print_lines<S: AsRef<str>>(lines: &[S]) {
    let mut out = std::io::stdout().lock();
    for l in lines {
        let _ = writeln!(out, "{}", l.as_ref());
    }
}

/// `$(...)` and `printf '%s\n'`: the text without its trailing newlines, as
/// one line more, or nothing when it is empty.
fn print_text(text: &str) {
    let t = text.trim_end_matches('\n');
    if !t.is_empty() {
        print_lines(&[t]);
    }
}

/// Whether `name` is a program on PATH.
fn on_path(env: &Env, name: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    env.get("PATH")
        .split(':')
        .filter(|d| !d.is_empty())
        .map(|d| Path::new(d).join(name))
        .any(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

/// Digits only, no leading zero, as every issue number the verbs take.
fn num(n: &str) -> Result<u64, Next> {
    match n.parse::<u64>() {
        Ok(v) if !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()) => Ok(v),
        _ => {
            say(format!("not an issue number: {n}"));
            Err(exit(64))
        }
    }
}

/// A verb the MCP server has no tool for: say which tool tehas lacks.
fn no_mcp(verb: &str, tool: &str) -> Next {
    say(format!(
        "{verb} is not available over MCP until tehas has {tool}"
    ));
    exit(69)
}

/// The skill's folder, from the adapter's path `mw-env.sh` exported.
fn skill_dir(env: &Env) -> Option<PathBuf> {
    Path::new(env.get("MW_ADAPTER_SH"))
        .ancestors()
        .nth(3)
        .map(Path::to_path_buf)
}

/// The words of MW_TRAITS that have no `traits/<key>-<value>.md`. Such a
/// word is allowed, but step 0 of a pass reads nothing for it.
fn traits_unread(env: &Env) -> Vec<String> {
    let Some(dir) = skill_dir(env).map(|d| d.join("traits")) else {
        return Vec::new();
    };
    env.get("MW_TRAITS")
        .split_whitespace()
        .filter(|w| {
            let (key, val) = w.split_once('=').unwrap_or((w, w));
            std::fs::File::open(dir.join(format!("{key}-{val}.md"))).is_err()
        })
        .map(str::to_owned)
        .collect()
}

/// One factory verb, `args` being what follows `factory`.
pub fn run(args: &[String], env: &Env) -> Next {
    // Run through scripts/factory, which loads and checks the settings
    // first. Called any other way, nothing is read (rule 2).
    for key in ["MW_FACTORY", "MW_REPO", "MW_ADAPTER", "MW_DISK_FLOOR_BYTES"] {
        if env.get(key).is_empty() {
            say(format!(
                "{key} is not set: run the verb through scripts/factory, which loads the settings"
            ));
            return exit(78);
        }
    }
    let verb = args.first().map_or("", String::as_str);
    if !VERBS.contains(&verb) {
        eprintln!("{USAGE}");
        return exit(64);
    }
    // The chat reads the factory's events itself, and a watch started in the
    // background outlives the agent at every shift change.
    if verb == "follow" && !env.get("MW_WATCHED").is_empty() {
        eprintln!("factory: the chat watches this factory, and its events come to you as messages");
        return exit(69);
    }
    // Once a pass, in step 1: a trait the pass reads nothing for looks covered
    // otherwise.
    if args.len() == 1 && verb == "status" {
        let unread = traits_unread(env);
        if !unread.is_empty() {
            eprintln!(
                "factory: no traits file for {}: nothing is read for them",
                unread.join(" ")
            );
        }
    }
    if env.get("MW_ADAPTER") != "tehas" {
        let mut adapter = Command::new(env.get("MW_ADAPTER_SH"));
        return exit(inherit(adapter.args(args)));
    }
    let t = match Tehas::new(env) {
        Ok(t) => t,
        Err(next) => return next,
    };
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    if t.mcp
        && let Some(next) = t.over_mcp(verb, arg(1))
    {
        return next;
    }
    t.verb(verb, args)
}

/// The tehas adapter, its settings read and checked.
struct Tehas<'a> {
    env: &'a Env,
    mcp: bool,
    factory: &'a str,
    repo: &'a str,
}

impl<'a> Tehas<'a> {
    fn new(env: &'a Env) -> Result<Tehas<'a>, Next> {
        let mcp = env.get("MW_REACH") == "mcp";
        if mcp {
            if !on_path(env, "industry-mcp") {
                say("MW_REACH=mcp needs industry-mcp on PATH");
                return Err(exit(78));
            }
            // Checked here as well as in industry-mcp, so follow, which reads
            // every other failure as the stream ending, stops on a setting
            // before it starts.
            for key in ["MW_MCP_URL", "MW_MCP_KEY_FILE"] {
                if env.get(key).is_empty() {
                    say(format!("MW_REACH=mcp needs {key}"));
                    return Err(exit(78));
                }
            }
            let key = env.get("MW_MCP_KEY_FILE");
            if std::fs::File::open(key).is_err() {
                say(format!("MW_MCP_KEY_FILE is not readable: {key}"));
                return Err(exit(78));
            }
        } else {
            for key in ["MW_SSH_HOST", "MW_SSH_USER"] {
                if env.get(key).is_empty() {
                    say(format!("the tehas adapter needs {key}"));
                    return Err(exit(78));
                }
            }
        }
        Ok(Tehas {
            env,
            mcp,
            factory: env.get("MW_FACTORY"),
            repo: env.get("MW_REPO"),
        })
    }

    fn floor(&self) -> &str {
        self.env.get("MW_DISK_FLOOR_BYTES")
    }

    fn config_dir(&self) -> PathBuf {
        match self.env.get("MW_CONFIG_DIR") {
            "" => Path::new(self.env.get("HOME")).join(".config/millwright"),
            d => PathBuf::from(d),
        }
    }

    /// ssh to the factory as its user.
    fn ssh(&self) -> Command {
        let mut c = Command::new("ssh");
        c.args(["-l", self.env.get("MW_SSH_USER")]);
        c.args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=20"]);
        c.args(["-o", "ServerAliveInterval=60"]);
        let key = self.env.get("MW_SSH_KEY");
        if !key.is_empty() {
            let key = match key.strip_prefix('~') {
                Some(rest) => format!("{}{rest}", self.env.get("HOME")),
                None => key.to_owned(),
            };
            c.args(["-i", &key, "-o", "IdentitiesOnly=yes"]);
        }
        c.arg(self.env.get("MW_SSH_HOST"));
        c
    }

    /// Only the factory's own command, with its settings loaded as a login
    /// would. Paths are relative to the factory user's home, where ssh starts.
    fn on_host(&self, remote: &str) -> Command {
        let mut c = self.ssh();
        c.arg(format!("source ~/tehas/env.sh; {remote}"));
        c
    }

    /// Industry's gate, the SSH host `industry workshop create` writes.
    fn gate(&self, request: &str) -> Command {
        let mut c = Command::new("ssh");
        c.arg(self.env.get("MW_GATE")).arg(request);
        c
    }

    fn has_gate(&self) -> bool {
        !self.env.get("MW_GATE").is_empty()
    }

    /// The disk probe over ssh, read here.
    fn probe(&self, depth: &str) -> Read {
        let mut c = self.ssh();
        c.arg(format!("bash -s -- \"$HOME\" {depth}"));
        capture(&mut c, Some(DISK_PROBE.as_bytes()), false)
    }

    fn disk_line(&self, probe: &str) -> Vec<String> {
        let lines = read::disk_lines(probe, self.floor());
        if lines.is_empty() {
            vec!["disk unknown".into()]
        } else {
            lines
        }
    }

    fn mcp(&self, args: &[&str]) -> Command {
        let mut c = Command::new("industry-mcp");
        c.args(args);
        c
    }

    /// The verbs that go another way over MCP. None for those that read only
    /// GitHub, which go the same way over either reach.
    fn over_mcp(&self, verb: &str, arg: &str) -> Option<Next> {
        Some(match verb {
            "status" => match arg {
                "--sweep" => self.mcp_sweep(),
                "" => exit(inherit(&mut self.mcp(&["status"]))),
                "--json" => exit(inherit(&mut self.mcp(&["status", "--json"]))),
                other => {
                    say(format!("status: unknown argument: {other}"));
                    exit(64)
                }
            },
            "history" => {
                if arg.is_empty() {
                    return Some(exit(inherit(&mut self.mcp(&["history"]))));
                }
                if let Err(next) = num(arg) {
                    return Some(next);
                }
                exit(inherit(&mut self.mcp(&["history", "--issue", arg])))
            }
            "follow" => self.mcp_follow(),
            "decisions" => {
                // The tool's own answer, newest last, as status gives
                // factory_status. Its limit is 1 to 200; the SSH path's
                // default of 15 holds here too.
                let n = if arg.is_empty() { "15" } else { arg };
                let n = match num(n) {
                    Ok(n) => n,
                    Err(next) => return Some(next),
                };
                if n > 200 {
                    say(format!("decisions reads at most 200, not {n}"));
                    return Some(exit(64));
                }
                let limit = format!("{{\"limit\":{n}}}");
                match inherit(&mut self.mcp(&["call", "factory_decisions", &limit])) {
                    69 => no_mcp("decisions", "factory_decisions"),
                    rc => exit(rc),
                }
            }
            "park-evidence" => {
                // The last stopped run as the park marker and its result log
                // give it. The branch and the kept worktree are not served;
                // the report says so.
                let n = match num(arg) {
                    Ok(n) => n,
                    Err(next) => return Some(next),
                };
                let issue = format!("{{\"issue\":{n}}}");
                match inherit(&mut self.mcp(&["call", "factory_park", &issue])) {
                    69 => no_mcp("park-evidence", "factory_park"),
                    rc => exit(rc),
                }
            }
            "takeover" => {
                // Over MCP there is no SSH to read the kept workspace with.
                // The factory finishes the cycle itself when asked on the
                // issue.
                say(
                    "takeover needs SSH reach; over MCP ask the factory to finish the cycle (the adapter's README, \"Asking the factory to finish\")",
                );
                exit(69)
            }
            "eras" => no_mcp("eras", "factory_sessions with the agent image"),
            "disk" | "clean" => {
                if !self.has_gate() {
                    say(format!(
                        "{verb} needs industry's gate over MCP: set MW_GATE, or until tehas has a tool for it"
                    ));
                    return Some(exit(69));
                }
                let known = matches!(
                    (verb, arg),
                    ("disk" | "clean", "") | ("disk", "--full") | ("clean", "--dry-run")
                );
                if !known {
                    say(format!("{verb}: unknown argument: {arg}"));
                    return Some(exit(64));
                }
                // The gate matches the request whole, so no trailing space.
                // The cleaner logs one line per removal: its closing lines
                // are what a pass reads.
                let mut request = format!("factory {verb} {}", self.factory);
                if !arg.is_empty() {
                    request.push(' ');
                    request.push_str(arg);
                }
                let r = capture(&mut self.gate(&request), None, false);
                let lines: Vec<&str> = r.out.lines().collect();
                print_lines(&lines[lines.len().saturating_sub(60)..]);
                exit(r.code)
            }
            _ => return None,
        })
    }

    fn mcp_sweep(&self) -> Next {
        // A factory a person drained or stopped through industry carries a
        // hold note. It is asked first, so a stopped factory, which answers
        // nothing else, still says it is held. A gate that cannot read the
        // note, or an older one without the verb, is no note: the pass then
        // looks at the factory, the safe side.
        let held = if self.has_gate() {
            let r = capture(
                &mut self.gate(&format!("factory hold {}", self.factory)),
                None,
                true,
            );
            r.out
                .lines()
                .find(|l| l.starts_with("held "))
                .unwrap_or("")
                .to_owned()
        } else {
            String::new()
        };
        // A refused /mcp (a key turned away, or 502 from the proxy) is read
        // from the factory's health page instead, after a `source` line;
        // industry-mcp does that and exits 77 only when the page is silent
        // too.
        let sweep = capture(&mut self.mcp(&["status-sweep"]), None, false);
        print_text(&sweep.out);
        print_text(&held);
        if !sweep.ok() {
            return exit(if held.is_empty() { sweep.code } else { 0 });
        }
        if !self.has_gate() {
            return exit(0);
        }
        let disk = capture(
            &mut self.gate(&format!("factory disk {}", self.factory)),
            None,
            false,
        );
        print_lines(&self.disk_line(&disk.out));
        exit(0)
    }

    fn mcp_follow(&self) -> Next {
        // A poll of the events since the cursor the mark keeps, over and
        // over: the server answers and closes, it does not stream.
        let mark = self
            .config_dir()
            .join(format!("{}.follow-mcp", self.factory));
        let mark = mark.to_string_lossy().into_owned();
        // A bad interval would poll the server as fast as it answers.
        let every = self.env.set("MW_FOLLOW_EVERY").unwrap_or("15");
        let secs = every
            .parse::<u64>()
            .ok()
            .filter(|s| *s >= 1 && every.bytes().all(|b| b.is_ascii_digit()));
        let Some(secs) = secs else {
            say(format!(
                "MW_FOLLOW_EVERY is whole seconds, at least 1, not {every}"
            ));
            return exit(78);
        };
        loop {
            match inherit(&mut self.mcp(&["events", "--mark", &mark])) {
                0 => {}
                69 => return no_mcp("follow", "factory_events"),
                // A bad argument or a setting (an emptied key file) is not an
                // outage.
                rc @ (64 | 78) => return exit(rc),
                _ => {
                    say("the event stream ended");
                    return exit(1);
                }
            }
            std::thread::sleep(Duration::from_secs(secs));
        }
    }

    fn verb(&self, verb: &str, args: &[String]) -> Next {
        let arg = |i: usize| args.get(i).map_or("", String::as_str);
        match verb {
            "status" => self.status(arg(1)),
            "decisions" => {
                // GAP: the dispatcher's reasons are only in its log.
                let n = if arg(1).is_empty() { "15" } else { arg(1) };
                let n = match num(n) {
                    Ok(n) => n,
                    Err(next) => return next,
                };
                // -a: one non-text byte in the log would make grep report
                // "binary file matches" and print no lines.
                let remote = format!(
                    "grep -aE ' (start|done|wait|skip|drop|tidy) #|ERROR|WARN' ~/tehas/logs/dispatch.log | tail -n {n}"
                );
                exit(if inherit(&mut self.on_host(&remote)) == 0 {
                    0
                } else {
                    1
                })
            }
            "history" => self.history(arg(1)),
            "park-evidence" => match num(arg(1)) {
                Ok(n) => self.park_evidence(n),
                Err(next) => next,
            },
            "chain" => match num(arg(1)) {
                Ok(n) => self.chain(n),
                Err(next) => next,
            },
            "overlap" => match num(arg(1)) {
                Ok(n) => self.own(&["overlap", "--repo", self.repo, &n.to_string()], None),
                Err(next) => next,
            },
            "takeover" => {
                // GAP: a stopped cycle's work is only in its kept workspace,
                // and the API has no way to get it out, short of asking the
                // factory to finish it (the README's "Asking the factory to
                // finish"). takeover reads it with the ssh settings.
                if let Err(next) = num(arg(1)) {
                    return next;
                }
                let mut own = vec!["takeover", "--repo", self.repo];
                own.extend(args[1..].iter().map(String::as_str));
                self.own(&own, None)
            }
            "stuck" | "titles" | "stale" | "merges" => self.pulls(verb),
            "follow" => self.follow(),
            "disk" => {
                // GAP: the factory reports no disk reading of its own.
                let depth = match arg(1) {
                    "" => "brief",
                    "--full" => "full",
                    other => {
                        say(format!("disk: unknown argument: {other}"));
                        return exit(64);
                    }
                };
                let mut c = self.ssh();
                c.arg(format!("bash -s -- \"$HOME\" {depth}"));
                let r = capture(&mut c, Some(DISK_PROBE.as_bytes()), false);
                print!("{}", r.out);
                exit(if r.ok() { 0 } else { 1 })
            }
            "clean" => {
                // GAP: tehasbot's, not yet in the factory API. The cleaner
                // takes only what the host can make again, and holds each
                // issue's lock while it does.
                let a = arg(1);
                if !a.is_empty() && a != "--dry-run" {
                    say(format!("clean: unknown argument: {a}"));
                    return exit(64);
                }
                let remote = format!(
                    "tehas/bin/tehasbot clean {a} 2>&1 | tail -n 60; exit ${{PIPESTATUS[0]}}"
                );
                exit(inherit(&mut self.on_host(&remote)))
            }
            "eras" => self.eras(),
            _ => exit(64),
        }
    }

    /// One of industry-millwright's own verbs, in this process.
    fn own(&self, args: &[&str], stdin: Option<String>) -> Next {
        Next::Verb {
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            stdin,
        }
    }

    fn status(&self, arg: &str) -> Next {
        match arg {
            "--json" => exit(inherit(&mut self.on_host("tehas/bin/tehas status --json"))),
            "--sweep" => self.sweep(),
            "" => exit(
                if inherit(&mut self.on_host("tehas/bin/tehas status")) == 0 {
                    0
                } else {
                    1
                },
            ),
            other => {
                say(format!("status: unknown argument: {other}"));
                exit(64)
            }
        }
    }

    fn sweep(&self) -> Next {
        // tehas status --json exits 1 on fail or stale and still prints the
        // object, so the output decides, not the exit status.
        let status = capture(
            &mut self.on_host("tehas/bin/tehas status --json"),
            None,
            false,
        );
        let lines = serde_json::from_str::<Value>(&status.out)
            .map_err(|e| e.to_string())
            .and_then(|v| read::status_lines(&v));
        match lines {
            Ok(lines) => print_lines(&lines),
            Err(_) => {
                say("no status from the factory");
                return exit(1);
            }
        }
        // Queued is what the dispatcher could start: demand.waiting counts
        // issues it holds (an open planning session, a blocker still open).
        // Ready issues that are not running or stopped, less those its last
        // poll named with skip or wait. -a: one non-text byte in the log
        // would make grep report "binary file matches" and print no lines,
        // so the count would read as none held.
        let log = capture(
            &mut self.on_host("grep -aE ' (wait|skip) #' ~/tehas/logs/dispatch.log | tail -n 200"),
            None,
            false,
        );
        let held = read::held(&log.out);
        let ready = capture(
            Command::new("gh").args([
                "issue",
                "list",
                "-R",
                self.repo,
                "--state",
                "open",
                "--label",
                label::READY,
                "--limit",
                "200",
                "--json",
                "number,labels",
            ]),
            None,
            false,
        );
        let queued = Some(&ready)
            .filter(|r| r.ok())
            .ok_or_else(|| format!("gh issue list: exit {}", ready.code))
            .and_then(|r| serde_json::from_str::<Value>(&r.out).map_err(|e| e.to_string()))
            .and_then(|v| read::queued(&v, &held));
        match queued {
            Ok(n) => print_lines(&[format!("queued {n}")]),
            // A count that was not read is no count: zero would read as an
            // empty queue (rule 2).
            Err(why) => {
                say(format!(
                    "{}: the ready issues not read: {why}",
                    self.factory
                ));
                return exit(1);
            }
        }
        // A stop is the newest time the stop label went on. An issue an open
        // pull request closes is in review, not stopped.
        let q = format!(
            "q=repo:{} is:issue is:open label:{}",
            self.repo,
            label::NEEDS_PERSON
        );
        let query = format!("query={}", read::STOPS_QUERY);
        let answer = capture(
            Command::new("gh").args(["api", "graphql", "-f", &q, "-f", &query]),
            None,
            false,
        );
        let stops = Some(&answer)
            .filter(|r| r.ok())
            .ok_or(())
            .and_then(|r| serde_json::from_str::<Value>(&r.out).map_err(|_| ()))
            .and_then(|v| read::stops(&v).map_err(|_| ()));
        let Ok(stops) = stops else {
            return exit(1);
        };
        if !stops.is_empty() {
            // A stop whose newest work run was a start the factory refused
            // before any step says `refused`: its cause is only in the park
            // comment. The word is all the history adds, so a history that
            // cannot be read leaves the stops as they are.
            let history = capture(
                &mut self.on_host("tehas/bin/tehas history --json"),
                None,
                true,
            );
            let refused = serde_json::from_str::<Value>(&history.out)
                .map(|h| read::refused(&h))
                .unwrap_or_default();
            print_lines(&read::mark_refused(&stops, &refused));
        }
        print_lines(&self.disk_line(&self.probe("brief").out));
        // Whether the line is blocked on merges, so a pass learns it from the
        // sweep alone (SKILL.md, "Stop feeding when the line waits on
        // merges"). The same read as `factory merges`, over GitHub. It is an
        // addition to the sweep, not one of its shared lines: a sweep that
        // cannot make the read prints no line at all, so that no pass takes a
        // missing count for a free line (rule 2). A pass that must decide
        // reads `factory merges`, which fails its verb rather than saying
        // nothing.
        let login = self.env.get("MW_FACTORY_LOGIN");
        if !login.is_empty() {
            let hours = match self.env.get("MW_MERGE_HOURS") {
                "" => "48",
                h => h,
            };
            if let Ok(lines) = merge::read(&Gh::ambient(), self.repo, login, hours, now()) {
                print_lines(&read::merge_counts(&lines));
            }
        }
        exit(0)
    }

    fn history(&self, issue: &str) -> Next {
        let remote = if issue.is_empty() {
            "tehas/bin/tehas history --json".to_owned()
        } else {
            match num(issue) {
                Ok(n) => format!("tehas/bin/tehas history --json --issue {n}"),
                Err(next) => return next,
            }
        };
        let r = capture(&mut self.on_host(&remote), None, false);
        let lines = Some(&r)
            .filter(|r| r.ok())
            .ok_or(())
            .and_then(|r| serde_json::from_str::<Value>(&r.out).map_err(|_| ()))
            .and_then(|v| read::cycle_lines(&v).map_err(|_| ()));
        match lines {
            Ok(lines) => {
                print_lines(&lines);
                exit(0)
            }
            Err(()) => exit(1),
        }
    }

    fn park_evidence(&self, n: u64) -> Next {
        // GAP: the failing checks of a parked run are only in its workspace
        // and logs; the API gives the cap, not the assertion.
        // A build that ran out of room fails like a bad change: read this
        // first.
        print_lines(&["== disk now (bytes: mount, free, total, floor)"]);
        print_lines(&self.disk_line(&self.probe("brief").out));
        print_lines(&["== last runs"]);
        let history = capture(
            &mut self.on_host(&format!("tehas/bin/tehas history --json --issue {n}")),
            None,
            false,
        );
        let history = serde_json::from_str::<Value>(&history.out).unwrap_or(Value::Null);
        print_lines(&read::last_runs(&history));
        // A person who took tehas:ready off after the run ended took the
        // issue out of the queue on purpose (a hand build, a hold): do not
        // requeue it.
        print_lines(&["== label changes by a person since the last end"]);
        let end = read::last_end(&history).unwrap_or_else(|| "0".into());
        let events = capture(
            Command::new("gh").args([
                "api",
                &format!("repos/{}/issues/{n}/events?per_page=100", self.repo),
                "--paginate",
                "--slurp",
            ]),
            None,
            true,
        );
        let events = serde_json::from_str::<Value>(&events.out).unwrap_or(Value::Null);
        print_lines(&read::label_changes(&events, &end));
        print_lines(&["== park comment"]);
        let issue = capture(
            Command::new("gh").args([
                "issue",
                "view",
                &n.to_string(),
                "-R",
                self.repo,
                "--json",
                "comments",
            ]),
            None,
            false,
        );
        if let Ok(v) = serde_json::from_str::<Value>(&issue.out) {
            print_lines(&[read::park_comment(&v)]);
        }
        // The newest run only: an older run's failures under a new park
        // mislead.
        print_lines(&["== failing checks (gate lines from the newest run)"]);
        inherit(&mut self.on_host(&FAILING.replace("@N@", &n.to_string())));
        print_lines(&["== the run's branch against main"]);
        inherit(&mut self.on_host(&BRANCH.replace("@N@", &n.to_string())));
        // Work a developer left uncommitted sits in the workspace's own
        // worktree, whose git link names the container's path: read it
        // against main with a scratch index, so nothing in the workspace
        // changes.
        print_lines(&["== uncommitted work in the kept worktree"]);
        exit(inherit(
            &mut self.on_host(&UNCOMMITTED.replace("@N@", &n.to_string())),
        ))
    }

    /// A GraphQL read for chain. A read GitHub refuses says so on one line
    /// and exits 2: an epic with no parts is also an answer, and the two must
    /// not look alike.
    fn graphql(&self, epic: u64, what: &str, vars: &[String], query: &str) -> Result<Value, Next> {
        let mut c = Command::new("gh");
        c.args(["api", "graphql"]);
        for v in vars {
            c.args(["-F", v]);
        }
        c.args(["-f", &format!("query={query}")]);
        let name = "gh api";
        let why = match bounded::run(name, &mut c, None, READ_BOUND, Kill::Child) {
            Ok(ran) if ran.status.success() => match serde_json::from_slice::<Value>(&ran.stdout) {
                Ok(v) if v.get("data").is_some_and(|d| !d.is_null()) => return Ok(v),
                _ => "the answer has no data".to_owned(),
            },
            Ok(ran) => String::from_utf8_lossy(&ran.stderr)
                .lines()
                .next()
                .filter(|l| !l.is_empty())
                .unwrap_or("gh failed")
                .to_owned(),
            Err(fail) => fail.why,
        };
        say(format!(
            "{}: chain #{epic}: GitHub not read ({what}): {why}",
            self.factory
        ));
        Err(exit(2))
    }

    fn chain(&self, n: u64) -> Next {
        // An epic's parts in order, each with where it is and what it waits
        // for. A part's blockers are the last tehas:blocked marker in its
        // comments, as the dispatcher reads them.
        let (owner, name) = self.repo.split_once('/').unwrap_or((self.repo, ""));
        let vars = |extra: &[String]| {
            let mut v = vec![format!("o={owner}"), format!("r={name}")];
            v.extend_from_slice(extra);
            v
        };
        let answer = match self.graphql(n, "epic", &vars(&[format!("n={n}")]), read::EPIC_QUERY) {
            Ok(a) => a,
            Err(next) => return next,
        };
        let Some((title, parts)) = read::epic(&answer) else {
            say(format!(
                "{}: chain #{n}: GitHub not read (epic): the answer has no issue",
                self.factory
            ));
            return exit(2);
        };
        print_lines(&[format!("#{n} epic: {title}")]);
        if parts.is_empty() {
            print_lines(&["no parts found"]);
            return exit(0);
        }
        let info = match self.graphql(n, "parts", &vars(&[]), &read::parts_query(&parts)) {
            Ok(a) => a,
            Err(next) => return next,
        };
        let blockers = read::blockers(&info);
        let states = if blockers.is_empty() {
            HashMap::new()
        } else {
            let answer =
                match self.graphql(n, "blockers", &vars(&[]), &read::blockers_query(&blockers)) {
                    Ok(a) => a,
                    Err(next) => return next,
                };
            match read::states(&answer) {
                Ok(s) => s,
                Err(_) => return exit(1),
            }
        };
        let lines: Vec<String> = parts
            .iter()
            .map(|p| read::part_line(&info, p, &states))
            .collect();
        print_lines(&lines);
        print_lines(&[read::head_line(&lines)]);
        exit(0)
    }

    fn pulls(&self, verb: &str) -> Next {
        let login = self.env.get("MW_FACTORY_LOGIN");
        if login.is_empty() {
            say(format!(
                "{verb} needs MW_FACTORY_LOGIN, the login the factory opens its pull requests as"
            ));
            return exit(78);
        }
        let mut own = vec![verb, "--repo", self.repo, "--login", login];
        let hours = |key: &str, unset: &'static str| match self.env.get(key) {
            "" => unset,
            h => h,
        };
        match verb {
            "merges" => {
                own.extend(["--hours", hours("MW_MERGE_HOURS", "48")]);
                self.own(&own, None)
            }
            "stale" => {
                own.extend(["--hours", hours("MW_STALE_HOURS", "12")]);
                let mw = self.env.get("MW_MILLWRIGHT_LOGIN");
                if !mw.is_empty() {
                    own.extend(["--ignore", mw]);
                }
                self.own(&own, None)
            }
            "titles" => {
                // The verb reads the features and holds the rule. No answer
                // is an empty input, and it then writes no title.
                let api = if !self.mcp {
                    capture(&mut self.on_host("tehas/bin/tehas api --json"), None, false).out
                } else if self.has_gate() {
                    capture(
                        &mut self.gate(&format!("factory api {}", self.factory)),
                        None,
                        false,
                    )
                    .out
                } else {
                    String::new()
                };
                own.push("--api-stdin");
                let api = format!("{}\n", api.trim_end_matches('\n'));
                self.own(&own, Some(api))
            }
            _ => self.own(&own, None),
        }
    }

    fn follow(&self) -> Next {
        // GAP: no event stream in the API; this tails the dispatcher and
        // refresh logs and keeps the lines a person would act on. A watch
        // ends and is started again; what was logged between is replayed
        // from the time of the last line this factory's watch printed.
        let mark = self.config_dir().join(format!("{}.follow", self.factory));
        let last = read::mark_time(&std::fs::read(&mark).unwrap_or_default());
        let remote = FOLLOW.replace("@LAST@", &last);
        let mut c = self.on_host(&remote);
        c.stdout(Stdio::piped());
        let mut child = match c.spawn() {
            Ok(child) => child,
            Err(e) => {
                say(format!("ssh: {e}"));
                say("the event stream ended");
                return exit(1);
            }
        };
        let mut keep = read::Follow::default();
        if let Some(out) = child.stdout.take() {
            let mut reader = BufReader::new(out);
            let mut raw = Vec::new();
            while reader.read_until(b'\n', &mut raw).is_ok_and(|n| n > 0) {
                let line = String::from_utf8_lossy(&raw);
                let line = line.trim_end_matches('\n');
                if let Some(shown) = keep.take(line) {
                    print_lines(&[&shown]);
                    if let Some(t) = read::line_time(&shown) {
                        let _ = std::fs::write(&mark, format!("{t}\n"));
                    }
                }
                raw.clear();
            }
        }
        let _ = child.wait();
        say("the event stream ended");
        exit(1)
    }

    fn eras(&self) -> Next {
        // Run outcomes grouped by the agent image in use when each run
        // started. GAP: the image boundaries come from the host's docker
        // images.
        let file = match self.env.get("MW_ERAS_FILE") {
            "" => self.config_dir().join(format!("{}.eras", self.factory)),
            f => PathBuf::from(f),
        };
        let history = capture(
            &mut self.on_host("tehas/bin/tehas history --json"),
            None,
            false,
        );
        let Some(history) = Some(&history)
            .filter(|r| r.ok())
            .and_then(|r| serde_json::from_str::<Value>(&r.out).ok())
            .filter(|h| h["cycles"].is_array())
        else {
            return exit(1);
        };
        let work: Vec<Value> = history["cycles"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["kind"] == "work")
            .cloned()
            .collect();
        let images = capture(
            &mut self.on_host("docker images --format \"{{.Tag}} {{.CreatedAt}}\" tehas/pi-rukas"),
            None,
            false,
        );
        if !images.ok() {
            return exit(1);
        }
        let mut eras = read::image_eras(&images.out);
        if let Ok(kept) = std::fs::read_to_string(&file) {
            eras.extend(kept.lines().map(str::to_owned));
        }
        eras.sort();
        eras.dedup();
        // Keep what the host showed, so a pruned image still bounds its era.
        if !eras.is_empty() {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&file, format!("{}\n", eras.join("\n")));
        }
        match read::eras_report(&work, &eras) {
            Ok(lines) => {
                print_lines(&lines);
                exit(0)
            }
            Err(why) => {
                say(format!("eras: {why}"));
                exit(1)
            }
        }
    }
}

fn now() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    i64::try_from(secs).unwrap_or(i64::MAX)
}

/// The gate lines of the issue's newest run, on the host.
const FAILING: &str = r#"w=~/tehas/work/*-@N@; r=$(ls -t ~/tehas/logs/work-@N@-*.jsonl 2>/dev/null | head -1); echo "run ${r:-none}"; [ -n "$r" ] || exit 0; out=$(grep -rhoE 'FAILED: [^\\"]{0,200}|FAIL  [^\\"]{0,120}' $w/.pi/work-state "$r" "$r.err" 2>/dev/null | sed -E 's/\\n.*//; s/ +(ok|skip|FAIL) {2,}.*//' | grep -v 'marker found)' | sort | uniq -c | sort -rn | head -15); echo "${out:-none: for a baseline-red park, run the gate on the base in a scratch checkout (README)}""#;

/// The run's branch against main, in its kept workspace.
const BRANCH: &str = r#"cd ~/tehas/work/*-@N@ 2>/dev/null && b=$(git branch --list 'feature/issue-@N@-*' | sed 's/^[*+ ]*//' | head -1) && [ -n "$b" ] && echo "$b" && git diff --stat main..."$b" | tail -8 && git status --short | head -5"#;

/// Uncommitted work in the kept worktree, read with a scratch index.
const UNCOMMITTED: &str = r#"w=$(ls -d ~/tehas/work/*-@N@ 2>/dev/null | head -1); t=$(ls -d $w/.worktrees/issue-@N@-* 2>/dev/null | head -1); [ -n "$t" ] || { echo none; exit 0; }; i=$(mktemp); cd "$t" && GIT_INDEX_FILE=$i git --git-dir=$w/.git --work-tree=. read-tree main && GIT_INDEX_FILE=$i git --git-dir=$w/.git --work-tree=. diff --stat main -- . ':!console/target*' ':!target' | tail -8; rm -f $i"#;

/// The dispatcher and refresh logs, replayed from the mark and then
/// followed.
const FOLLOW: &str = r#"logs="$HOME/tehas/logs/dispatch.log $HOME/tehas/logs/refresh.log"; [ -z '@LAST@' ] || tail -q -n 3000 $logs 2>/dev/null | awk -v t='@LAST@' '/^20[0-9][0-9]-/ && $1 > t' | sort; tail -q -n0 -F $logs 2>/dev/null"#;
