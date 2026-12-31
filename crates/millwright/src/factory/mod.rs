//! `industry-millwright factory`: millwright's verbs against one factory,
//! for `scripts/factory`, which loads the settings (`mw-env.sh`) and hands
//! over. The tehas adapter is here; an adapter of another kind is still a
//! script, `adapters/<name>/factory.sh`, and runs as before.
//!
//! The tehas adapter talks to the factory only as the factory API allows
//! (AGENTS.md rule 1): its own commands as its user over SSH, through
//! factory-api's `Factory` handle over millwright's `Backend` (`backend`),
//! or its read-only MCP server through `industry-mcp`, and the repository
//! reads on tehas's ports (`board`).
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
//! industry's gate. `MW_FACTORY_LOGIN` for stuck, titles and stale.
//!
//! The adapter's children, ssh, `industry-mcp` and an adapter script,
//! inherit this process's environment: the scripts read their `MW_`
//! settings from it. What a read's child says on stderr comes back through
//! here and goes on to ours with what looks secret hidden
//! (`redact::mask`), since a pass's transcript keeps our stderr and a
//! remote error can print a value. What a read prints that we pass on as
//! it came (`print_raw`, `print_text`) is masked the same way, since the
//! transcript keeps our stdout too. What a read of the host shows (`shown`:
//! `decisions` and park-evidence's failing checks) and the last lines of
//! `disk` and `clean` (`print_last`) are masked too.

mod backend;
mod board;
pub(crate) mod read;

pub use board::{Chain, Park, Sites, chain, park, queued, stops};

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use factory_api::factory::{Asked, Factory};
use factory_api::{History, HistoryLines, Status};
use tehas_ports::Site;

use crate::NotRead;
use crate::site::{self, Operator, Said};
use backend::{Ssh, answer, now, ran};
use bounded::{self, Kill, Out};

/// What `industry-millwright` does after a factory verb: exit, or run one of
/// its own verbs in this process, with `stdin` as its input where given.
pub enum Next {
    Exit(u8),
    Verb {
        args: Vec<String>,
        stdin: Option<String>,
    },
}

pub const USAGE: &str = queue::fill!(
    "usage: MW_FACTORY=<name> scripts/factory <verb> [args]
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
  park-evidence <n>    why issue n's last run stopped: the failing checks;
                       exit 2 when the adapter was not read, or the host
                       broke off (it says NOT READ TO THE END). The run's
                       branch and its uncommitted work are not read
  follow               events as they happen, one line each, until killed;
                       with MW_WATCHED set the chat keeps the watch, so it
                       exits 69
  eras                 run outcomes grouped by the agent version in use
  chain <epic>         the epic's parts in order: done, review, running,
                       parked, waits (and on what), can start, not queued;
                       then the head, the parts that run or can start;
                       exit 0 read, 2 the adapter was not read, 64 a bad
                       argument
  overlap <issue>      each running cycle, ready issue and open pull
                       request whose paths meet the paths the issue
                       names, one a line:
                         running #<n> <shared paths>
                         ready #<n> <shared paths>
                         pull #<n> <shared paths>
                       exit 0 none, 1 an overlap, 2 the adapter was not
                       read, 3 the issue names no paths
  blockers             the dead ends of the factory's queue, by the last sync
                       of industry's workshop: that the factory is paused;
                       each issue that only a person
                       can free and that holds others, with those; for issues
                       that wait on each other, one circle and the one link
                       in it that a person has to cut, and the next circle
                       once that is cut; the links the workshop takes back
                       by itself and those that stay.
                       exit 0 no dead ends, which is not that an issue can
                       start: the factory can be paused, and one that waits
                       for a person and holds no other is none; 1 dead ends; 2 the queue was not read, or not
                       all of it, or its report is missing or too old
  stuck                the factory's open pull requests that are stopped:
                         stuck #<pr> issue=<n> cap=<cap> draft=<yes|no>
                           since=<ISO time> for=<age> <title>
                         left #<pr> <why its state was not read>
                       with - for what the adapter does not say.
                       exit 0 read, 2 the adapter was not read, 78 a
                       setting
  titles               the state labels of its pull requests, by the rule
                       in the adapter's README, and an old title prefix off:
                         labelled #<pr> <label>   put on
                         unlabelled #<pr> <label> taken off
                         titled #<pr> <title>    an old prefix taken off
                         failed #<pr> <why>      not written
                         left #<pr> <why>        state not read, nothing written
                       exit 0 read, 2 the adapter was not read, 3 tehas
                       api not read, so nothing written, 78 a setting
  stale                the stopped or questioned issues with no open pull
                       request, and the factory's pull requests, that
                       nobody but MW_MILLWRIGHT_LOGIN has touched for
                       MW_STALE_HOURS (12 unset), oldest first:
                         stale issue #<n> last=<ISO> by=<login> for=<age>
                           mw=<ISO|-> <title>
                         stale pull #<n> issue=<n> last=<ISO> by=<login>
                           for=<age> mw=<ISO|-> draft=<yes|no>
                           conflict=<yes|no|unknown> also=<n,...|->
                           closed=<yes|no|-> takeover=<yes|no> <title>
                       mw=<ISO>: the millwright acted since anyone else
                       touched it. conflict=unknown: the code host has not
                       worked it out. also=: other open pull requests that
                       close the issue. closed=: whether that issue is
                       closed.
                       takeover=yes: it conflicts at a head industry asked
                       the factory to refresh, the factory took or declined
                       that ask MW_STALE_HOURS ago or more, no refresh is
                       queued, no other pull request closes the issue and
                       the issue is open. Industry asks only while the
                       issue carries {label::AWAITING_MERGE} or
                       {label::NEEDS_PERSON}. The asks come from industry
                       status --json through MW_GATE; without it every
                       pull request is takeover=no.
                       exit 0 read, 2 the adapter was not read, 78 a
                       setting
  disk [--full]        the disk: free and total per file system, and with
                       --full where the space went
  clean [--dry-run]    one run of the factory's own cleaner, or what it
                       would take
exit: the adapter's; 78 settings missing; 64 an unknown verb; 69 a verb
the adapter cannot reach this factory for (MW_REACH=mcp, no tool yet).
For blockers, chain, overlap, park-evidence, stuck, titles and stale, 2 is a read
that failed, with one line on stderr naming the factory or its repository, the
read and why: never take it for \"nothing found\", which exits 0.
The tehas adapter's own exits: 0 done, 1 the host did not answer, 77 the
MCP server refused the request (401, 403, 405, or 502 from its proxy), and
for status the health page did not answer either."
);

/// `industry-mcp status --json`: industry-mcp's own verb for the whole
/// status object, its words split on single spaces, which its parser takes
/// and `status --json` over MCP sends.
pub const MCP_STATUS_JSON: &str = "status --json";

const VERBS: &[&str] = &[
    "status",
    "decisions",
    "history",
    "park-evidence",
    "follow",
    "eras",
    "chain",
    "overlap",
    "blockers",
    "stuck",
    "titles",
    "stale",
    "disk",
    "clean",
];

/// How long a read the adapter captures may take before it is given up.
const READ_BOUND: Duration = Duration::from_secs(300);

/// How long a read of the host that is shown ([`shown`]) may bring no line. The
/// two of them walk a run's records or a log and print at their end, so
/// the time is that of the reads captured over the same `ssh`. A connection
/// that died is not what it is for: `ssh` itself finds that in about three
/// minutes (`ServerAliveInterval`), and says so in its own words first.
const SILENCE: Duration = READ_BOUND;

/// The most that is read of one answer.
const READ_MAX: usize = 64 << 20;

/// The settings `mw-env.sh` loaded, as the one scan of the process
/// environment read them (#2131: the scan belongs to `main`; a getter here
/// reads the map, never the environment again).
pub struct Env {
    vars: HashMap<String, String>,
}

impl Env {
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

/// The words of a note that a run without the gate writes before it reads on. It is no
/// reason why a read failed.
pub(crate) const NO_GATE: &str = "no gate to industry's host";

/// Says that `what` goes through industry's gate, which this run does not
/// hold, and `so`, what it leaves undone. An agent session of the workshop
/// holds none: the gate is a host's, above the agent's scope.
fn no_gate(what: &str, so: &str) {
    say(format!(
        "{what}: {NO_GATE}: MW_GATE is unset, as in an agent session of the \
         workshop, which holds none; {so}"
    ));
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

/// A child's stderr, on to ours with what looks secret hidden. Bytes that
/// are not UTF-8 go on as U+FFFD: the mask reads text.
fn forward(stderr: &[u8]) {
    if stderr.is_empty() {
        return;
    }
    let text = redact::mask(&String::from_utf8_lossy(stderr));
    let _ = std::io::stderr().write_all(text.as_bytes());
}

/// Runs `cmd` with its output read here. What it says on stderr goes on to
/// ours, masked ([`forward`]), unless `quiet`.
fn capture(cmd: &mut Command, input: Option<&[u8]>, quiet: bool) -> Read {
    let name = cmd.get_program().to_string_lossy().into_owned();
    match bounded::run(
        &name,
        cmd,
        input,
        READ_BOUND,
        Kill::Child,
        Out::Capture(READ_MAX),
    ) {
        Ok(ran) => {
            if !quiet {
                forward(&ran.stderr);
            }
            Read {
                code: code_of(ran.status),
                out: String::from_utf8_lossy(&ran.stdout).into_owned(),
            }
        }
        Err(fail) => {
            if !quiet {
                forward(&fail.stderr);
                if fail.timed_out || fail.kind == ErrorKind::FileTooLarge {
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

/// Runs `cmd`, a read of a factory's host over ssh, and shows what it
/// printed, on each end what came on it, with what looks secret hidden: its
/// exit code. The mask needs the whole text, for a block over lines, so the
/// lines are shown when the read ends.
///
/// Err for a read that broke off, never one that found nothing: it printed
/// nothing for `silence` and was ended, ssh lost the host, or a signal ended
/// the host's command. What had come is shown then too ([`clean`]). An answer
/// of more than `cap` bytes ends the read, and none of it is shown.
fn shown(cmd: &mut Command, silence: Duration, cap: usize) -> Result<u8, NotRead> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let ran = bounded::run_until_silent(&name, cmd, silence, Kill::Child, cap);
    let (stdout, stderr, ended) = match ran {
        Ok(ran) => {
            let ended = match code_of(ran.status) {
                255 => Err("ssh ended with 255: the host was not reached, or was lost".to_owned()),
                // A shell's word for a command that a signal ended.
                code @ 129..=159 => Err(format!("signal {} ended it", code - 128)),
                code => Ok(code),
            };
            (ran.stdout, ran.stderr, ended)
        }
        Err(fail) if fail.timed_out => {
            let why =
                format!("stopped after {silence:?} with no line: what is above is not all of it");
            (fail.stdout, fail.stderr, Err(why))
        }
        Err(fail) if fail.kind == ErrorKind::FileTooLarge => {
            let why = format!("{}, so none of it is shown", fail.why);
            (fail.stdout, fail.stderr, Err(why))
        }
        Err(fail) => {
            say(&fail.why);
            (fail.stdout, fail.stderr, Ok(127))
        }
    };
    let text = clean(&stdout, ended.is_ok());
    let text = text.trim_end_matches('\n');
    if !text.is_empty() {
        print_lines(&[text]);
    }
    let _ = std::io::stderr().write_all(clean(&stderr, ended.is_ok()).as_bytes());
    ended.map_err(NotRead::NoAnswer)
}

/// What a read printed, as it may be shown: masked, then without control
/// characters. Of one that is not `whole`, a last line that did not end is
/// left out, and that is said: it may hold the first half of a secret, which
/// is too short for the mask to know.
fn clean(bytes: &[u8], whole: bool) -> String {
    let text = String::from_utf8_lossy(bytes);
    let ends = text.rfind('\n').map_or(0, |at| at + 1);
    if whole || ends == text.len() {
        return bounded::plain(&redact::mask(&text));
    }
    let shown = bounded::plain(&redact::mask(&text[..ends]));
    format!("{shown}(a line that did not end is left out)\n")
}

/// The last lines of what the cleaner or the gate printed, which are what a
/// pass reads. Masked before they are cut, so a block that begins above them
/// is hidden too.
fn print_last(text: &str) {
    let text = redact::mask(text);
    let lines: Vec<&str> = text.lines().collect();
    print_lines(&lines[lines.len().saturating_sub(60)..]);
}

fn print_lines<S: AsRef<str>>(lines: &[S]) {
    let mut out = std::io::stdout().lock();
    for l in lines {
        let _ = writeln!(out, "{}", l.as_ref());
    }
}

/// A command's output as it printed it, with what looks secret hidden.
/// The whole text is masked at once, so a block over lines is seen whole.
fn print_raw(text: &str) {
    let text = redact::mask(text);
    let _ = std::io::stdout().lock().write_all(text.as_bytes());
}

/// `$(...)` and `printf '%s\n'`: the text without its trailing newlines, as
/// one line more, or nothing when it is empty. Masked as [`print_raw`].
fn print_text(text: &str) {
    let text = redact::mask(text);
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

/// A verb the MCP server has no tool for: say what tehas lacks. Its tools
/// are named in industry-mcp, which millwright asks by verb.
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
    // Industry's own queue: no adapter and no factory is asked.
    if verb == "blockers" {
        return match args {
            [_] => exit(standing(env.get("MW_FACTORY"))),
            _ => {
                say("blockers: it takes no argument");
                exit(64)
            }
        };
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

/// Prints what stands in the queue of `factory`, which the workshop on this
/// machine is asked for: [`crate::blockers`]'s exit code, and 2 where the
/// workshop gave no answer.
fn standing(factory: &str) -> u8 {
    let mut workshop = Command::new("industry-workshop");
    let r = capture(workshop.args(["queue", factory]), None, false);
    if !r.ok() {
        let why = match r.code {
            127 => "industry-workshop is not on PATH, or did not start".to_owned(),
            code => format!("industry-workshop queue ended with {code}"),
        };
        say(format!(
            "{factory}: blockers: the queue was not read: {why}"
        ));
        return 2;
    }
    let (text, code) = crate::blockers(factory, &r.out, net::now());
    print_raw(&text);
    if code == 2 {
        say(format!("{factory}: blockers: the queue was not read whole"));
    }
    code
}

/// What `status --sweep` reads, each asked when the sweep comes to it:
/// the factory's host over SSH, and GitHub on the operator's site.
pub trait SweepReads {
    /// The factory's status: `tehas status --json`'s object, read whatever
    /// its exit says: tehas exits 3 on fail or stale and still prints the
    /// object, and so does it on 1. Err when the answer did not read.
    fn status(&self) -> Result<Status, NotRead>;
    /// The dispatcher log's last `wait` and `skip` lines.
    fn dispatch_log(&self) -> String;
    /// The ready issues the dispatcher could start ([`board::queued`]),
    /// less those `held`.
    fn queued(&self, held: &[String]) -> Result<usize, NotRead>;
    /// The `stopped` lines ([`board::stops`]).
    fn stopped(&self) -> Result<Vec<String>, NotRead>;
    /// `tehas history --json`'s answer, read; Err when it did not read.
    fn history(&self) -> Result<History, NotRead>;
    /// The disk lines of `tehas disk --json`; empty when it did not read.
    fn disk(&self) -> String;
}

/// `status --sweep` of `factory`, each line given to `out` as it is read,
/// so a person watching sees the sweep go and a sweep cut short keeps what
/// it read: the factory's status lines, the queued count and the stops
/// from GitHub, a stop marked `refused` when its newest work run was a
/// start the factory refused, and the disk against `floor`; 0. A status
/// that does not read, or a count or stops GitHub did not give, ends the
/// lines there with 1: none would read as an empty queue or no stops
/// (rule 2).
pub fn sweep(reads: &dyn SweepReads, factory: &str, floor: &str, out: &mut dyn FnMut(&str)) -> u8 {
    let Ok(status) = reads.status() else {
        say("no status from the factory");
        return 1;
    };
    read::status_lines(&status).iter().for_each(|l| out(l));
    // Queued is what the dispatcher could start: demand.waiting counts
    // issues it holds (an open planning session, a blocker still open).
    // Ready issues that are not running or stopped, less those its last
    // poll named with skip or wait.
    let held = read::held(&reads.dispatch_log());
    match reads.queued(&held) {
        Ok(n) => out(&format!("queued {n}")),
        Err(why) => {
            say(format!("{factory}: the ready issues not read: {why}"));
            return 1;
        }
    }
    let stops = match reads.stopped() {
        Ok(s) => s,
        Err(why) => {
            stops_not_read(factory, &why);
            return 1;
        }
    };
    if !stops.is_empty() {
        // A stop whose newest work run was a start the factory refused
        // before any step says `refused`: its cause is only in the park
        // comment. The word is all the history adds, so a history that
        // cannot be read leaves the stops as they are.
        let refused = reads
            .history()
            .map(|h| read::refused(&read::cycles(&h)))
            .unwrap_or_default();
        read::mark_refused(&stops, &refused)
            .iter()
            .for_each(|l| out(l));
    }
    disk_line(&reads.disk(), floor).iter().for_each(|l| out(l));
    0
}

/// Says that the stops of `factory` were not read, over SSH or MCP alike.
fn stops_not_read(factory: &str, why: &NotRead) {
    say(format!("{factory}: the stops not read: {why}"));
}

/// The disk lines against `floor`, or `disk unknown` when there are none:
/// a disk not read is said, never left out.
fn disk_line(disk: &str, floor: &str) -> Vec<String> {
    let lines = read::disk_lines(disk, floor);
    if lines.is_empty() {
        vec!["disk unknown".into()]
    } else {
        lines
    }
}

/// The factory gave no answer at all.
fn no_answer() -> NotRead {
    NotRead::NoAnswer("the factory did not answer".to_owned())
}

impl SweepReads for Tehas<'_> {
    fn status(&self) -> Result<Status, NotRead> {
        now(self.tehas(false).status_read_any())
            .ok_or_else(no_answer)?
            .map_err(|e| NotRead::Malformed(e.to_string()))
    }

    fn dispatch_log(&self) -> String {
        // -a: one non-text byte in the log would make grep report "binary
        // file matches" and print no lines, so the count would read as
        // none held.
        capture(
            &mut self.on_host("grep -aE ' (wait|skip) #' ~/tehas/logs/dispatch.log | tail -n 200"),
            None,
            false,
        )
        .out
    }

    fn queued(&self, held: &[String]) -> Result<usize, NotRead> {
        self.on_site(async |site, said| board::queued(site, said, held).await)
            .map_err(NotRead::NoAnswer)
    }

    fn stopped(&self) -> Result<Vec<String>, NotRead> {
        self.on_site(async |site, said| board::stops(site, said).await)
            .map_err(NotRead::NoAnswer)
    }

    fn history(&self) -> Result<History, NotRead> {
        // A history that did not answer reads as none, as it always did.
        now(self.tehas(true).history_read(None))
            .ok_or_else(no_answer)?
            .map_err(|e| NotRead::Malformed(e.to_string()))
    }

    fn disk(&self) -> String {
        self.disk_brief()
    }
}

/// What `park-evidence <n>` reads, each asked when the verb comes to it:
/// the factory's host over SSH, and GitHub on the operator's site.
pub trait ParkReads {
    /// The disk lines of `tehas disk --json`; empty when it did not read.
    fn disk(&self) -> String;
    /// `tehas history --json --issue <n>`'s answer, read; Err when the
    /// command did not answer or the answer did not read.
    fn runs(&self, n: u64) -> Result<History, NotRead>;
    /// Issue `n`'s label changes since `end` and its park comment
    /// ([`board::park`]).
    fn park(&self, n: u64, end: Option<tehas_ports::At>) -> Result<Park, NotRead>;
    /// The failing gate lines of issue `n`'s newest run, and the read's exit;
    /// Err when it did not come to its end, after the lines it gave.
    /// The host's own lines go to `out`, or straight to our stdout.
    fn failing(&self, n: u64, out: &mut dyn FnMut(&str)) -> Result<u8, NotRead>;
}

/// `park-evidence <n>` of `factory`, each line given to `out` as it is
/// read: the disk against `floor`, the last runs, a person's label changes
/// since the last end, the park comment, then the failing checks from the
/// host, and last that the run's branch is not read ([`WORK_NOT_READ`]). The
/// exit is the failing checks'; 2 when GitHub did not give the label changes
/// and the comment, which are then never printed as none (rule 2), and 2 when
/// the host broke off, which says so under its lines.
pub fn park_evidence(
    reads: &dyn ParkReads,
    factory: &str,
    n: u64,
    floor: &str,
    out: &mut dyn FnMut(&str),
) -> u8 {
    // GAP: the failing checks of a parked run are only in its workspace
    // and logs; the API gives the cap, not the assertion.
    // A build that ran out of room fails like a bad change: read this
    // first.
    out("== disk now (bytes: mount, free, total, floor)");
    disk_line(&reads.disk(), floor).iter().for_each(|l| out(l));
    out("== last runs");
    let history = reads.runs(n).map(|h| read::cycles(&h)).unwrap_or_default();
    read::last_runs(&history).iter().for_each(|l| out(l));
    // A person who took tehas:ready off after the run ended took the
    // issue out of the queue on purpose (a hand build, a hold): do not
    // requeue it.
    out("== label changes by a person since the last end");
    let end = read::last_end(&history)
        .as_deref()
        .and_then(read::epoch)
        .map(tehas_ports::At::new);
    let park = match reads.park(n, end) {
        Ok(p) => {
            p.label_changes.iter().for_each(|l| out(l));
            out("== park comment");
            out(&p.comment);
            true
        }
        Err(why) => {
            say(format!("{factory}: #{n} not read: {why}"));
            out("== park comment");
            false
        }
    };
    // The newest run only: an older run's failures under a new park
    // mislead.
    out("== failing checks (gate lines from the newest run)");
    let failing = to_its_end(reads.failing(n, out), out);
    out("== the run's branch and its uncommitted work");
    out(WORK_NOT_READ);
    // The failing checks are printed all the same; a label change or a
    // park comment not read is never taken for none, and neither are checks
    // that broke off.
    match (park, failing) {
        (true, Some(rc)) => rc,
        _ => 2,
    }
}

/// The exit of a host's section; None for one that broke off, which says so
/// under the lines it gave.
fn to_its_end(got: Result<u8, NotRead>, out: &mut dyn FnMut(&str)) -> Option<u8> {
    match got {
        Ok(rc) => Some(rc),
        Err(why) => {
            out(&format!("NOT READ TO THE END: {why}"));
            None
        }
    }
}

// The host's sections go to our stdout themselves ([`shown`]), and one is not
// cut while it brings lines; `out` is not theirs.
impl ParkReads for Tehas<'_> {
    fn disk(&self) -> String {
        self.disk_brief()
    }

    fn runs(&self, n: u64) -> Result<History, NotRead> {
        // park_evidence checked the number before any section.
        match self.tehas(false).history_issue(n) {
            Some(asked) => now(asked.run_history())
                .ok_or_else(no_answer)?
                .map_err(|e| NotRead::Malformed(e.to_string())),
            None => Err(NotRead::NotAsked(format!(
                "not an issue number tehas takes: {n}"
            ))),
        }
    }

    fn park(&self, n: u64, end: Option<tehas_ports::At>) -> Result<Park, NotRead> {
        self.on_site(async |site, said| board::park(site, said, n, end).await)
            .map_err(NotRead::NoAnswer)
    }

    fn failing(&self, n: u64, _: &mut dyn FnMut(&str)) -> Result<u8, NotRead> {
        self.shown_on_host(&FAILING.replace("@N@", &n.to_string()))
    }
}

/// The tehas adapter, its settings read and checked.
struct Tehas<'a> {
    env: &'a Env,
    mcp: bool,
    factory: &'a str,
    repo: &'a str,
    operator: Operator,
    /// The runtime every read of GitHub runs on: a site is bound to the
    /// runtime it was made on, and the operator keeps its sites.
    rt: OnceCell<tokio::runtime::Runtime>,
    /// The factory's host over ssh, its stderr ours, and the same with its
    /// stderr dropped.
    loud: Ssh<'a>,
    quiet: Ssh<'a>,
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
            // before it starts. Where the factory's record is named, the record
            // says whether they are needed: industry-mcp reads it, and ends
            // with 78 where one is missing then.
            let by_record = !env.get("MW_READ_RECORDS").is_empty();
            for key in ["MW_MCP_URL", "MW_MCP_KEY_FILE"] {
                if !by_record && env.get(key).is_empty() {
                    say(format!("MW_REACH=mcp needs {key}"));
                    return Err(exit(78));
                }
            }
            let key = env.get("MW_MCP_KEY_FILE");
            if !by_record && std::fs::File::open(key).is_err() {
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
            operator: Operator::default(),
            rt: OnceCell::new(),
            loud: Ssh::new(env, false),
            quiet: Ssh::new(env, true),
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

    /// The factory, reached one way: factory-api's handle over the ssh
    /// backend. What its commands say on stderr goes on to ours unless
    /// `quiet`.
    fn tehas(&self, quiet: bool) -> Factory<'_, Ssh<'a>> {
        Factory::new(if quiet { &self.quiet } else { &self.loud }, self.factory)
    }

    /// `tehas history --json --issue <n>`. A number factory-api refuses
    /// (past `factory_api::ISSUE_MAX`) is refused here too, with 64, and
    /// nothing runs.
    fn history_issue(&self, n: u64) -> Result<Asked<'_, Ssh<'a>>, Next> {
        match self.tehas(false).history_issue(n) {
            Some(asked) => Ok(asked),
            None => {
                say(format!("not an issue number tehas takes: {n}"));
                Err(exit(64))
            }
        }
    }

    /// A GAP read on the factory's host: a shell line over the same login,
    /// for what the factory API has no answer to yet.
    fn on_host(&self, remote: &str) -> Command {
        self.loud.shell(remote)
    }

    /// [`on_host`](Tehas::on_host), its lines [`shown`].
    fn shown_on_host(&self, remote: &str) -> Result<u8, NotRead> {
        shown(&mut self.on_host(remote), SILENCE, READ_MAX)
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

    /// The factory's own `tehas disk [--full] --json` over ssh, as the lines
    /// of `factory_api::disk`: the text `factory disk` gives through
    /// industry's gate too. A command that failed, or an answer that does not
    /// read, is an error and never an empty disk.
    fn disk_read(&self, full: bool) -> Result<Vec<String>, String> {
        let shown = factory_api::factory::shown(&factory_api::disk::disk_args(full));
        let r = ran(self.tehas(false).disk(full));
        if !r.ok() {
            return Err(format!("{shown}: exit {}", r.code));
        }
        factory_api::disk::Disk::read(&shown, r.out.as_bytes()).map(|d| d.lines())
    }

    /// The sweep's disk lines over ssh: none when the read failed, which
    /// [`disk_line`] says as `disk unknown`.
    fn disk_brief(&self) -> String {
        self.disk_read(false)
            .map(|l| l.join("\n"))
            .unwrap_or_default()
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
                "--json" => exit(inherit(
                    &mut self.mcp(&MCP_STATUS_JSON.split(' ').collect::<Vec<_>>()),
                )),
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
                // factory_status. industry-mcp owns the limit, its default
                // and its bounds: a number it refuses exits 64 with its own
                // words.
                let mut words = vec!["decisions"];
                if !arg.is_empty() {
                    words.push(arg);
                }
                match inherit(&mut self.mcp(&words)) {
                    69 => no_mcp("decisions", "a tool of decisions"),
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
                match inherit(&mut self.mcp(&["park-evidence", &n.to_string()])) {
                    69 => no_mcp("park-evidence", "a tool of park evidence"),
                    rc => exit(rc),
                }
            }
            "eras" => no_mcp("eras", "the agent image on its sessions"),
            "disk" | "clean" => {
                if !self.has_gate() {
                    no_gate(
                        verb,
                        "a person runs it through industry on the host, until tehas has a tool for it",
                    );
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
                print_last(&r.out);
                exit(r.code)
            }
            _ => return None,
        })
    }

    /// One read of the factory's repository on its operator site
    /// (`board`), with what the handles met said once after it. A site
    /// that cannot be made is a read that failed.
    fn on_site<T>(
        &self,
        read: impl AsyncFnOnce(&Arc<dyn Site>, &Said) -> Result<T, String>,
    ) -> Result<T, String> {
        let rt = match self.rt.get() {
            Some(rt) => rt,
            None => {
                let rt = site::runtime()?;
                self.rt.get_or_init(|| rt)
            }
        };
        let said = Said::default();
        let got = rt.block_on(async {
            let site = self.operator.site(self.repo)?;
            read(&site, &said).await
        });
        site::say(self.repo, &said);
        got
    }

    /// The `stopped` lines, from GitHub (`board::stops`). Stops that cannot
    /// be read fail the sweep, since none would read as no stops (rule 2).
    fn stops(&self) -> Result<Vec<String>, Next> {
        self.stopped().map_err(|why| {
            stops_not_read(self.factory, &why);
            exit(1)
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
            no_gate(
                "status",
                &format!(
                    "whether a person drained or stopped {}, and its disk, are not read",
                    self.factory
                ),
            );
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
        // Which issues are stopped is read from GitHub, as over SSH: the
        // factory's ticket lists are not read (#826). The factory adds only
        // its words: `refused` for a start it refused before any step, and
        // `not read` for a stop whose newest run the sessions did not
        // give. A stop plain would read as one whose run was not a
        // refusal, so the words of every stop are kept, and a `refused`
        // read that fails at large says so of every stop.
        let stops = match self.stops() {
            Ok(s) => s,
            Err(next) => return next,
        };
        if !stops.is_empty() {
            let numbers: Vec<&str> = stops
                .iter()
                .filter_map(|l| l.split_whitespace().nth(1))
                .collect();
            let mut args = vec!["refused"];
            args.extend(&numbers);
            let r = capture(&mut self.mcp(&args), None, true);
            let (refused, unread) = if r.ok() {
                let mut refused = HashSet::new();
                let mut unread = HashSet::new();
                for l in r.out.lines() {
                    if let Some(n) = l.strip_prefix("refused ") {
                        refused.insert(n.trim().to_owned());
                    } else if let Some(n) = l.strip_prefix("not read ") {
                        unread.insert(n.trim().to_owned());
                    }
                }
                (refused, unread)
            } else {
                // The read itself did not answer: every stop's word is
                // unknown, and none of them is said as not refused.
                (
                    HashSet::new(),
                    numbers.iter().map(|n| (*n).to_owned()).collect(),
                )
            };
            print_lines(&read::mark_words(&stops, &refused, &unread));
        }
        if !self.has_gate() {
            return exit(0);
        }
        let disk = capture(
            &mut self.gate(&format!("factory disk {}", self.factory)),
            None,
            false,
        );
        print_lines(&disk_line(&disk.out, self.floor()));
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
                69 => return no_mcp("follow", "a tool of events"),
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
                match self.shown_on_host(&remote) {
                    Ok(0) => exit(0),
                    Ok(_) => exit(1),
                    // A log with no such line exits 0.
                    Err(why) => {
                        say(format!("{}: decisions: {why}", self.factory));
                        exit(1)
                    }
                }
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
            "stuck" | "titles" | "stale" => self.pulls(verb),
            "follow" => self.follow(),
            "disk" => {
                let full = match arg(1) {
                    "" => false,
                    "--full" => true,
                    other => {
                        say(format!("disk: unknown argument: {other}"));
                        return exit(64);
                    }
                };
                match self.disk_read(full) {
                    Ok(lines) => {
                        print_lines(&lines);
                        exit(0)
                    }
                    Err(e) => {
                        say(e);
                        exit(1)
                    }
                }
            }
            "clean" => {
                let dry_run = match arg(1) {
                    "" => false,
                    "--dry-run" => true,
                    other => {
                        say(format!("clean: unknown argument: {other}"));
                        return exit(64);
                    }
                };
                // The cleaner logs a line per removal: its closing lines are
                // what a pass reads.
                let r = self
                    .loud
                    .tehasbot(&factory_api::factory::clean_args(dry_run));
                print_last(&r.out);
                exit(r.code)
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
            // The factory's answer and its exit, 3 for fail or stale among
            // them. A command that gave no answer (it failed, the host did
            // not answer within the bound) prints nothing: a cut object is
            // no status.
            "--json" => {
                let Some(r) = answer(self.tehas(false).status()) else {
                    return exit(1);
                };
                print_raw(&r.out);
                exit(r.code)
            }
            "--sweep" => self.sweep(),
            // The text, and 0 only when the factory says all is well, as
            // 1.x: its 3 is 1 here.
            "" => {
                let Some(r) = answer(self.tehas(false).status_text()) else {
                    return exit(1);
                };
                print_raw(&r.out);
                exit(if r.ok() { 0 } else { 1 })
            }
            other => {
                say(format!("status: unknown argument: {other}"));
                exit(64)
            }
        }
    }

    fn sweep(&self) -> Next {
        exit(sweep(self, self.factory, self.floor(), &mut |l| {
            print_lines(&[l]);
        }))
    }

    fn history(&self, issue: &str) -> Next {
        let lines = if issue.is_empty() {
            let r = ran(self.tehas(false).history());
            Some(&r).filter(|r| r.ok()).ok_or(()).and_then(|r| {
                let shown = factory_api::factory::shown(&factory_api::history_all());
                HistoryLines::read(&shown, r.out.as_bytes())
                    .map(|h| read::cycle_lines(&h))
                    .map_err(|_| ())
            })
        } else {
            let n = match num(issue) {
                Ok(n) => n,
                Err(next) => return next,
            };
            match self.history_issue(n) {
                Ok(asked) => match now(asked.run_history_lines()) {
                    Some(Ok(h)) => Ok(read::cycle_lines(&h)),
                    _ => Err(()),
                },
                Err(next) => return next,
            }
        };
        match lines {
            Ok(lines) => {
                print_lines(&lines);
                exit(0)
            }
            Err(()) => exit(1),
        }
    }

    fn park_evidence(&self, n: u64) -> Next {
        // Refused before any section, as a number that is not one.
        if let Err(next) = self.history_issue(n) {
            return next;
        }
        exit(park_evidence(
            self,
            self.factory,
            n,
            self.floor(),
            &mut |l| {
                print_lines(&[l]);
            },
        ))
    }

    fn chain(&self, n: u64) -> Next {
        // An epic's parts in order, each with where it is and what it waits
        // for (`board::chain`). A read GitHub refuses says so on one line
        // and exits 2: an epic with no parts is also an answer, and the two
        // must not look alike.
        let others = |repo: &str| self.operator.site(repo);
        let chain = self
            .on_site(async |site, said| Ok(board::chain(site, said, &others, self.repo, n).await));
        let chain = match chain {
            Ok(c) => c,
            Err(why) => board::Chain {
                lines: Vec::new(),
                failed: Some(("epic", why)),
            },
        };
        print_lines(&chain.lines);
        match chain.failed {
            None => exit(0),
            Some((what, why)) => {
                say(format!(
                    "{}: chain #{n}: the adapter was not read ({what}): {why}",
                    self.factory
                ));
                exit(2)
            }
        }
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
            "stale" => {
                own.extend(["--hours", hours("MW_STALE_HOURS", crate::mem::STALE_HOURS)]);
                let mw = self.env.get("MW_MILLWRIGHT_LOGIN");
                if !mw.is_empty() {
                    own.extend(["--ignore", mw]);
                }
                // The takeover reads industry's refresh asks. With no gate
                // the verb says it read none, and takes nothing over.
                if !self.has_gate() {
                    no_gate("stale", "no refresh ask is read, and nothing is taken over");
                    return self.own(&own, None);
                }
                let status = capture(&mut self.gate("status --json"), None, false).out;
                own.extend(["--industry-stdin", self.factory]);
                self.own(&own, Some(status))
            }
            "titles" => {
                // The verb reads the features and holds the rule. No answer
                // is an empty input, and it then writes no title.
                let api = if !self.mcp {
                    ran(self.tehas(false).api()).out
                } else if self.has_gate() {
                    capture(
                        &mut self.gate(&format!("factory api {}", self.factory)),
                        None,
                        false,
                    )
                    .out
                } else {
                    no_gate("titles", "tehas api is not read, and no title is written");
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
        let history = match now(self.tehas(false).history_read(None)) {
            Some(Ok(h)) => h,
            Some(Err(e)) => {
                say(format!("eras: {e}"));
                return exit(1);
            }
            None => return exit(1),
        };
        let work: Vec<factory_api::Cycle> = history
            .cycles
            .into_iter()
            .filter(|c| c.kind == factory_api::CycleKind::Work)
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

/// The gate lines of the issue's newest run, on the host.
const FAILING: &str = r#"w=~/tehas/work/*-@N@; r=$(ls -t ~/tehas/logs/work-@N@-*.jsonl 2>/dev/null | head -1); echo "run ${r:-none}"; [ -n "$r" ] || exit 0; out=$(grep -rhoE 'FAILED: [^\\"]{0,200}|FAIL  [^\\"]{0,120}' $w/.pi/work-state $w/.pi/lean-state "$r" "$r.err" 2>/dev/null | sed -E 's/\\n.*//; s/ +(ok|skip|FAIL) {2,}.*//' | grep -v 'marker found)' | sort | uniq -c | sort -rn | head -15); echo "${out:-none: for a baseline-red park, run the gate on the base in a scratch checkout (README)}""#;

/// What park-evidence says in the place of the run's branch: the factory's
/// manual says how its work is taken out of a kept workspace.
const WORK_NOT_READ: &str = "not read: take the branch out as the factory's manual says, under Troubleshooting, \"Taking work out of a kept workspace\"";

/// The dispatcher and refresh logs, replayed from the mark and then
/// followed.
const FOLLOW: &str = r#"logs="$HOME/tehas/logs/dispatch.log $HOME/tehas/logs/refresh.log"; [ -z '@LAST@' ] || tail -q -n 3000 $logs 2>/dev/null | awk -v t='@LAST@' '/^20[0-9][0-9]-/ && $1 > t' | sort; tail -q -n0 -F $logs 2>/dev/null"#;

#[cfg(test)]
mod tests {
    use super::{Env, shown};
    use crate::NotRead;
    use std::collections::HashMap;
    use std::process::Command;
    use std::time::{Duration, Instant};

    #[test]
    fn a_read_of_the_host_that_goes_silent_is_ended_and_is_no_exit_code() {
        let sh = |line: &str, silence: u64| {
            let mut c = Command::new("timeout");
            c.args(["20", "sh", "-c", line]);
            shown(&mut c, Duration::from_millis(silence), 1 << 10)
        };
        let began = Instant::now();
        let why = "stopped after 700ms with no line: what is above is not all of it".to_owned();
        assert_eq!(sh("echo begun; sleep 8", 700), Err(NotRead::NoAnswer(why)));
        assert!(began.elapsed() < Duration::from_secs(6));
        // Lines that keep coming are not cut, and the code is the read's.
        let slow = "for i in 1 2 3 4 5; do echo $i; sleep 0.3; done; exit 3";
        assert_eq!(sh(slow, 1000), Ok(3));
        let none = Duration::from_secs(5);
        assert_eq!(
            shown(&mut Command::new("no-such-program"), none, 9),
            Ok(127)
        );
        // More than is kept is said, and none of it is shown: it has no end.
        let much = sh(
            "i=0; while [ $i -lt 400 ]; do i=$((i+1)); echo $i; done",
            5000,
        );
        let why = "timeout: its answer was longer than the 1024 bytes that are read of \
                   it, so none of it is shown";
        assert_eq!(much, Err(NotRead::NoAnswer(why.to_owned())));
    }

    #[test]
    fn env_reads_only_the_map_it_was_handed() {
        // PATH is set in every process: a getter that read the environment
        // again would answer it. An empty map answers unset.
        let env = Env::of(HashMap::new());
        assert_eq!(env.get("PATH"), "");
        assert_eq!(env.set("PATH"), None);
        // The map's value is the answer, whatever the environment holds.
        let mut vars = HashMap::new();
        vars.insert("PATH".to_string(), "sentinel".to_string());
        let env = Env::of(vars);
        assert_eq!(env.get("PATH"), "sentinel");
        assert_eq!(env.set("PATH"), Some("sentinel"));
    }
}
