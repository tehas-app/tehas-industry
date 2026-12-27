//! The live recorder of Incus's answers (IND-G1 slice 2). Ignored in the
//! gate: an operator runs it by hand against a lab host with Incus 7.7 or
//! later, reached over ssh, where `sudo incus` works:
//!
//! ```text
//! INDUSTRY_RECORD_INCUS=1 INDUSTRY_RECORD_SSH=<ssh target> \
//!   cargo test --locked -p provision --test it incus::record::live \
//!   -- --ignored --exact --nocapture
//! ```
//!
//! It drives the real adapter, `IncusMachines`, against one throwaway alpine
//! container and writes each line, the length of its input, its status, its
//! output and the first line of its standard error, scrubbed of addresses,
//! home paths, the host's name and the container's random suffix, to
//! `tests/samples/incus/live/`.
//!
//! Its guards hold in code, each with a test below that needs no host:
//! 1. a line names only `industry-record-<suffix>` (or the never-made
//!    `<that>-gone`), or it is refused before it is sent;
//! 2. one launch, of alpine from the `images:` remote, and no profile,
//!    network or storage line;
//! 3. `incus version` first, and nothing more below 7.7;
//! 4. the cleanup runs even on a failure, and fails loudly when anything
//!    named `industry-record-*` is left;
//! 5. no admin, daemon, server config or upgrade line;
//! 6. a time limit on every line, on the host and here.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use factory_api::factory::quote;
use provision::Output;
use provision::create::{Runner, System};
use provision::{
    Force, GuestCommand, GuestPath, How, Image, IncusMachines, Kind, Line, MachineHost,
    MachineName, MachineSpec, MachineState, Machines, Mode, Nic, Note, Owner, PutFile, Run, Sample,
    Size, Target, Transport, UserName, Who,
};

const PREFIX: &str = "industry-record-";
const ALPINE: &str = "images:alpine/3.22";
/// The list the cleanup reads: every recorder's instance, this run's or not.
const LEFT: [&str; 6] = ["list", "--format", "csv", "-c", "n", "^industry-record-"];
const LEAST: (u32, u32) = (7, 7);
/// What the samples call the instance, so a replay names it the same way
/// every time.
const SCRUBBED_NAME: &str = "industry-record-x";

/// This run's instance, and a name of the same run that is never made.
#[derive(Clone, Debug)]
struct Names {
    name: String,
    gone: String,
}

impl Names {
    fn new(suffix: &str) -> Names {
        let name = format!("{PREFIX}{suffix}");
        Names {
            gone: format!("{name}-gone"),
            name,
        }
    }

    fn random() -> Names {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.write_u32(std::process::id());
        Names::new(&format!("{:08x}", h.finish() as u32))
    }

    fn ours(&self, n: &str) -> bool {
        n == self.name || n == self.gone
    }
}

/// What the recorder may send: guards 1, 2 and 5.
struct Guard {
    names: Names,
    launched: Cell<bool>,
}

impl Guard {
    fn new(names: Names) -> Guard {
        Guard {
            names,
            launched: Cell::new(false),
        }
    }

    /// Ok for a line the recorder may send. A launch counts when it is
    /// checked, so a second one is refused even when the first failed.
    fn check(&self, argv: &[String]) -> Result<(), String> {
        let a: Vec<&str> = argv.iter().map(String::as_str).collect();
        let refuse = |why: &str| Err(format!("refused before sending ({why}): {}", a.join(" ")));
        let named = |n: &str| {
            if self.names.ours(n) {
                Ok(())
            } else {
                refuse("names an instance not the recorder's")
            }
        };
        let Some((&"incus", rest)) = a.split_first() else {
            return refuse("not an incus line");
        };
        match rest {
            ["version"] | ["--version"] => Ok(()),
            r if r == LEFT => Ok(()),
            ["launch", image, n, flags @ ..] => {
                if self.launched.get() {
                    return refuse("a second launch");
                }
                if *image != ALPINE {
                    return refuse("not the alpine image");
                }
                if *n != self.names.name {
                    return refuse("launches an instance not the recorder's");
                }
                if !launch_flags(flags) {
                    return refuse("a launch flag beyond limits and the nic");
                }
                self.launched.set(true);
                Ok(())
            }
            ["info" | "start" | "stop" | "delete", n] => named(n),
            ["stop" | "delete", "--force", n] => named(n),
            ["query", path] => match path
                .strip_prefix("/1.0/instances/")
                .and_then(|p| p.strip_suffix("/state"))
            {
                Some(n) => named(n),
                None => refuse("a query not of an instance's state"),
            },
            ["exec", n, "--", ..] => named(n),
            ["config", "get", n, key] if note_key(key) || limit_key(key) => named(n),
            ["config", "set", n, key, _] if note_key(key) => named(n),
            ["config", "set", n, sets @ ..]
                if !sets.is_empty() && sets.iter().all(|s| limit_set(s)) =>
            {
                named(n)
            }
            ["config", "unset", n, key] if note_key(key) => named(n),
            ["config", "device", "get", n, "eth0", key] if nic_key(key) => named(n),
            ["config", "device", "set" | "override", n, "eth0", sets @ ..]
                if !sets.is_empty() && sets.iter().all(|s| nic_set(s)) =>
            {
                named(n)
            }
            _ => refuse("not a line the recorder sends"),
        }
    }
}

fn note_key(k: &str) -> bool {
    k.starts_with("user.industry.")
}

fn limit_key(k: &str) -> bool {
    k == "limits.cpu" || k == "limits.memory"
}

fn limit_set(s: &str) -> bool {
    s.split_once('=').is_some_and(|(k, _)| limit_key(k))
}

/// The nic settings the recorder may change: never an address.
fn nic_key(k: &str) -> bool {
    k == "security.port_isolation" || k == "security.ipv4_filtering" || k == "ipv4.address"
}

fn nic_set(s: &str) -> bool {
    s.starts_with("security.port_isolation=") || s.starts_with("security.ipv4_filtering=")
}

fn launch_flags(flags: &[&str]) -> bool {
    flags.len().is_multiple_of(2)
        && flags.chunks(2).all(|p| match p {
            ["-c", set] => limit_set(set),
            ["--device", set] => set.strip_prefix("eth0,").is_some_and(nic_set),
            _ => false,
        })
}

/// Guard 3: both sides of `incus version` at 7.7 or later.
fn version_ok(text: &str) -> Result<(), String> {
    let side = |label: &str| -> Result<(u32, u32), String> {
        let v = text
            .lines()
            .find_map(|l| l.trim().strip_prefix(label))
            .ok_or_else(|| format!("`incus version` names no {label:?}: {text:?}"))?;
        let mut parts = v.trim().split('.');
        let mut part = || parts.next().and_then(|p| p.parse().ok());
        match (part(), part()) {
            (Some(major), Some(minor)) => Ok((major, minor)),
            _ => Err(format!("{label} {v:?} does not read as a version")),
        }
    };
    for label in ["Client version:", "Server version:"] {
        let v = side(label)?;
        if v < LEAST {
            return Err(format!(
                "{label} {}.{} is below {}.{}: no recording",
                v.0, v.1, LEAST.0, LEAST.1
            ));
        }
    }
    Ok(())
}

/// Guard 6: how long one line may take on the host. Here it is given 15 s
/// more, for ssh.
fn limit(argv: &[String]) -> Duration {
    match argv.get(1).map(String::as_str) {
        Some("launch") => Duration::from_secs(600),
        Some("start" | "stop" | "delete") => Duration::from_secs(180),
        _ => Duration::from_secs(60),
    }
}

const SSH_SLACK: Duration = Duration::from_secs(15);

/// The ssh target, from the operator: never written in the code.
#[derive(Clone, Debug)]
struct SshTarget(String);

impl SshTarget {
    fn new(t: &str) -> Result<SshTarget, String> {
        let ok = !t.is_empty()
            && t.len() <= 255
            && !t.starts_with('-')
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '@'));
        if ok {
            Ok(SshTarget(t.to_owned()))
        } else {
            Err(format!("INDUSTRY_RECORD_SSH {t:?} is not an ssh host"))
        }
    }

    fn host(&self) -> &str {
        self.0.rsplit('@').next().unwrap_or(&self.0)
    }

    fn user(&self) -> Option<&str> {
        self.0.rsplit_once('@').map(|(u, _)| u)
    }
}

/// ssh's words for one incus line: `timeout` on the host as well as the
/// bound here, so a line ssh lost does not run on.
fn ssh_args(target: &SshTarget, sudo: bool, argv: &[String]) -> Vec<String> {
    let mut remote: Vec<String> = Vec::new();
    if sudo {
        remote.extend(["sudo".to_owned(), "-n".to_owned()]);
    }
    remote.extend([
        "timeout".to_owned(),
        "-k".to_owned(),
        "5".to_owned(),
        limit(argv).as_secs().to_string(),
    ]);
    remote.extend(argv.iter().map(|a| quote(a)));
    vec![
        "-o".to_owned(),
        "BatchMode=yes".to_owned(),
        "-o".to_owned(),
        "ConnectTimeout=10".to_owned(),
        target.0.clone(),
        remote.join(" "),
    ]
}

/// Carries a checked line to Incus.
trait Wire {
    fn run(&self, argv: &[String], stdin: Option<&[u8]>, sudo: bool) -> io::Result<Output>;
}

struct SshWire(SshTarget);

impl Wire for SshWire {
    fn run(&self, argv: &[String], stdin: Option<&[u8]>, sudo: bool) -> io::Result<Output> {
        let args = ssh_args(&self.0, sudo, argv);
        let bound = limit(argv) + SSH_SLACK;
        match stdin {
            Some(s) => System.input_within("ssh", &args, s, bound),
            None => System.ask_within("ssh", &args, bound),
        }
    }
}

/// Addresses, home paths, the host's name and the random suffix out of a
/// text. Each address keeps one stand-in for the whole recording.
struct Scrub {
    words: Vec<(String, String)>,
    /// The ssh user, replaced only as a whole word.
    user: Option<String>,
    seen: RefCell<Vec<(String, String)>>,
}

impl Scrub {
    fn new(names: &Names, host: Option<&str>, user: Option<&str>) -> Scrub {
        let mut words = vec![
            (names.gone.clone(), format!("{SCRUBBED_NAME}-gone")),
            (names.name.clone(), SCRUBBED_NAME.to_owned()),
        ];
        if let Some(h) = host.filter(|h| !h.is_empty()) {
            words.push((h.to_owned(), "<host>".to_owned()));
        }
        Scrub {
            words,
            user: user.filter(|u| !u.is_empty()).map(str::to_owned),
            seen: RefCell::new(Vec::new()),
        }
    }

    fn text(&self, s: &str) -> String {
        let mut out = String::new();
        let mut run = String::new();
        for c in s.chars() {
            if c.is_ascii_hexdigit() || c == ':' || c == '.' {
                run.push(c);
            } else {
                out.push_str(&self.address(&run));
                run.clear();
                out.push(c);
            }
        }
        out.push_str(&self.address(&run));
        for (from, to) in &self.words {
            out = out.replace(from.as_str(), to);
        }
        if let Some(u) = &self.user {
            out = whole_word(&out, u, "<user>");
        }
        home(&out)
    }

    /// A run of address characters, its stand-in if it is an address. A
    /// trailing `.` or `:` is punctuation.
    fn address(&self, run: &str) -> String {
        let core = run.trim_end_matches(['.', ':']);
        let tail = &run[core.len()..];
        let kind = if let Ok(v4) = core.parse::<Ipv4Addr>() {
            (!v4.is_loopback() && !v4.is_unspecified()).then_some(0)
        } else if let Ok(v6) = core.parse::<Ipv6Addr>() {
            if v6.is_unicast_link_local() {
                Some(3)
            } else {
                (!v6.is_loopback() && !v6.is_unspecified()).then_some(1)
            }
        } else if is_mac(core) {
            Some(2)
        } else {
            None
        };
        let Some(kind) = kind else {
            // `<address>:<port>`, or a word ending in `:` before one.
            if core.contains('.') && core.contains(':') {
                let parts: Vec<String> = core.split(':').map(|p| self.address(p)).collect();
                return format!("{}{tail}", parts.join(":"));
            }
            return run.to_owned();
        };
        let mut seen = self.seen.borrow_mut();
        if let Some((_, to)) = seen.iter().find(|(f, _)| f == core) {
            return format!("{to}{tail}");
        }
        let i = seen.len() + 1;
        let to = match kind {
            0 => format!("192.0.2.{}", i.min(254)),
            1 => format!("2001:db8::{i:x}"),
            3 => format!("fe80::{i:x}"),
            _ => format!("00:16:3e:00:00:{:02x}", i.min(255)),
        };
        seen.push((core.to_owned(), to.clone()));
        format!("{to}{tail}")
    }
}

/// `s` with each `word` that stands alone, not inside a longer word, as `to`.
fn whole_word(s: &str, word: &str, to: &str) -> String {
    let part =
        |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(word) {
        let (before, after) = (&rest[..i], &rest[i + word.len()..]);
        let alone = !part(before.chars().next_back()) && !part(after.chars().next());
        out.push_str(before);
        out.push_str(if alone { to } else { word });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn is_mac(s: &str) -> bool {
    let parts: Vec<&str> = s.split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// `/home/<anyone>` as `/home/<user>`.
fn home(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("/home/") {
        out.push_str(&rest[..i + "/home/".len()]);
        rest = &rest[i + "/home/".len()..];
        let end = rest.find(['/', ' ', '"', '\'', ':']).unwrap_or(rest.len());
        out.push_str("<user>");
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// One run of the recorder: what it may send, how, and what it kept.
struct Live<W: Wire> {
    guard: Guard,
    wire: W,
    scrub: Scrub,
    /// What a recorded line is said to be; none for a line not kept.
    step: RefCell<Option<String>>,
    kept: RefCell<Vec<Sample>>,
    denied: RefCell<Vec<Sample>>,
}

impl<W: Wire> Live<W> {
    fn new(names: Names, wire: W, host: Option<&str>, user: Option<&str>) -> Live<W> {
        Live {
            scrub: Scrub::new(&names, host, user),
            guard: Guard::new(names),
            wire,
            step: RefCell::new(None),
            kept: RefCell::new(Vec::new()),
            denied: RefCell::new(Vec::new()),
        }
    }

    fn step(&self, what: &str) {
        *self.step.borrow_mut() = Some(what.to_owned());
    }

    /// A line of the recorder's own, checked first.
    fn send(&self, argv: &[String], stdin: Option<&[u8]>) -> io::Result<Output> {
        self.guard
            .check(argv)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        self.sent(argv, stdin, true)
    }

    /// A line already checked: run, and kept when a step names it.
    fn sent(&self, argv: &[String], stdin: Option<&[u8]>, sudo: bool) -> io::Result<Output> {
        let began = Instant::now();
        let answer = self.wire.run(argv, stdin, sudo);
        let ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
        let Some(from) = self.step.borrow().clone() else {
            return answer;
        };
        let s = |t: &str| self.scrub.text(t);
        let mut sample = Sample {
            from: s(&from),
            argv: argv.iter().map(|a| s(a)).collect(),
            stdin_len: stdin.map(<[u8]>::len),
            status: None,
            stdout: String::new(),
            stderr: String::new(),
            ms,
            timeout: false,
            spawn: None,
        };
        match &answer {
            Ok(out) => {
                sample.status = out.status;
                sample.stdout = s(&String::from_utf8_lossy(&out.stdout));
                sample.stderr = s(&out.stderr);
                // `timeout` on the host ended it.
                sample.timeout = out.status == Some(124) && began.elapsed() >= limit(argv);
            }
            Err(e) if e.kind() == io::ErrorKind::TimedOut => sample.timeout = true,
            Err(e) => sample.spawn = Some(s(&e.to_string())),
        }
        if sudo { &self.kept } else { &self.denied }
            .borrow_mut()
            .push(sample);
        answer
    }

    /// Guard 4: the instance stopped and deleted, then nothing of any
    /// recorder's left. Not recorded.
    fn clean(&self) -> Result<(), String> {
        *self.step.borrow_mut() = None;
        let n = self.guard.names.name.clone();
        let _ = self.send(&incus(&["stop", "--force", &n]), None);
        let _ = self.send(&incus(&["delete", &n]), None);
        let out = self
            .send(&incus(&LEFT), None)
            .map_err(|e| format!("the check that nothing is left: {e}"))?;
        if !out.ok() {
            return Err(format!("the check that nothing is left: {}", out.failure()));
        }
        let left: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        if left.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "LEFT ON THE HOST: {left:?}; remove each with `sudo incus delete --force <name>`"
            ))
        }
    }
}

fn incus(words: &[&str]) -> Vec<String> {
    std::iter::once("incus")
        .chain(words.iter().copied())
        .map(str::to_owned)
        .collect()
}

/// Runs the cleanup when dropped, on a failure as on success.
struct Cleanup<'a, W: Wire>(&'a Live<W>);

impl<W: Wire> Drop for Cleanup<'_, W> {
    fn drop(&mut self) {
        if let Err(e) = self.0.clean() {
            if std::thread::panicking() {
                eprintln!("\n!!! the recorder's cleanup failed: {e}\n");
            } else {
                panic!("the recorder's cleanup failed: {e}");
            }
        }
    }
}

/// The adapter's transport: each line checked, then carried. A refused
/// line stops the recorder before anything is sent.
struct Via<'a, W: Wire> {
    live: &'a Live<W>,
    sudo: bool,
}

impl<W: Wire> Transport for Via<'_, W> {
    fn call(&self, line: &Line, stdin: Option<&[u8]>, how: How) -> io::Result<Output> {
        let argv = line.argv();
        if let Err(e) = self.live.guard.check(&argv) {
            panic!("{e}");
        }
        let out = self.live.sent(&argv, stdin, self.sudo)?;
        // What each way keeps, as today's runner keeps it.
        Ok(match how {
            How::RunWithin(_) => Output {
                stdout: Vec::new(),
                stderr: String::new(),
                ..out
            },
            How::RunLastErrorWithin(_) => Output {
                stdout: Vec::new(),
                ..out
            },
            _ => out,
        })
    }

    fn pause(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

fn machines<W: Wire>(live: &Live<W>, sudo: bool) -> IncusMachines<Via<'_, W>> {
    IncusMachines::new(Via { live, sudo })
}

fn sh(script: &str) -> Run {
    Run::new(
        Who::Root,
        GuestCommand::new("sh", &["-c", script]).unwrap(),
        Duration::from_secs(25),
    )
}

/// What the plan lists, through the adapter, in order. Each answer is
/// printed for the operator; the samples are the record.
fn record<W: Wire>(live: &Live<W>) {
    let m = machines(live, true);
    let names = &live.guard.names;
    let n = Target::Factory(MachineName::new(&names.name).unwrap());
    let gone = Target::Factory(MachineName::new(&names.gone).unwrap());
    let mn = MachineName::new(&names.name).unwrap();
    let say = |what: &str, got: &dyn std::fmt::Debug| eprintln!("{what}: {got:?}");
    let nic = Nic {
        port_isolated: false,
        ipv4: None,
        ipv4_filtered: false,
    };

    live.step("--version");
    say("version", &m.version());
    live.step("query of an instance that is not there: not found");
    say("state of the missing", &m.state(&gone));
    live.step("info of an instance not there yet, then its launch");
    let spec = MachineSpec {
        image: Image::new(ALPINE).unwrap(),
        size: Size::new(1, 512).unwrap(),
        apparmor: None,
        nic,
        kind: Kind::Service,
    };
    m.launch(&n, &spec).expect("the launch");
    live.step("the state JSON of a running instance");
    say("state", &m.state(&n));
    live.step("the state JSON again, read for the root disk");
    say("root disk", &m.root_disk(&mn).map(|d| d.used));
    live.step("start of a running instance: already running");
    say("start", &m.start(&n));
    live.step("config get of a key not set: empty");
    say("note", &m.note(&mn, Note::Hold));
    live.step("config set of a note");
    say("set note", &m.set_note(&mn, Note::Hold, "recorded"));
    live.step("config get of a key set");
    say("note", &m.note(&mn, Note::Hold));
    live.step("config unset of a note");
    say("clear note", &m.clear_note(&mn, Note::Hold));
    live.step("config get of the limits");
    say("limits", &m.limits(&n));
    live.step("config set of the limits");
    say("resize", &m.resize(&n, Size::new(1, 256).unwrap()));
    live.step("config device get of the instance's own nic");
    say("nic", &m.nic(&n));
    live.step("config device get, then set, of the instance's own nic");
    say("set nic", &m.set_nic(&n, &nic));
    live.step("config device override of a device the instance has: already exists");
    let line = incus(&[
        "config",
        "device",
        "override",
        &names.name,
        "eth0",
        "security.port_isolation=false",
    ]);
    say("override", &live.send(&line, None));
    live.step("exec exiting 0");
    say("exec 0", &m.exec(&n, &sh("true")));
    live.step("exec exiting 1 with no Error: line");
    say("exec 1", &m.exec(&n, &sh("exit 1")));
    live.step("exec exiting 1 with the guest's own Error: line");
    say(
        "exec 1 Error:",
        &m.exec(&n, &sh("echo 'Error: the guest says so' >&2; exit 1")),
    );
    live.step("exec exiting 3");
    say("exec 3", &m.exec(&n, &sh("exit 3")));
    live.step("exec under a guest limit of 1 s that it outlasts: timeout in the guest");
    let slow = Run {
        guest_limit: Some(Duration::from_secs(1)),
        ..sh("sleep 5")
    };
    say("exec limit", &m.exec(&n, &slow));
    live.step("put: a body over standard input");
    let file = PutFile {
        alone: false,
        path: GuestPath::new("/root/recorded").unwrap(),
        owner: Owner::Root,
        mode: Mode::new(0o600).unwrap(),
    };
    say(
        "put",
        &m.put(&n, &file, &provision::Secret::new("recorded\n")),
    );
    live.step("cat of a file there");
    say("read", &m.read(&n, &file.path));
    live.step("cat of a file not there");
    say(
        "read missing",
        &m.read(&n, &GuestPath::new("/root/not-there").unwrap()),
    );
    live.step("id of a user");
    say("ids", &m.ids(&n, &UserName::new("root").unwrap()));
    live.step("stop of a running instance");
    say("stop", &m.stop(&n));
    live.step("stop of a stopped instance: already stopped");
    say("stop again", &m.stop(&n));
    live.step("the state JSON of a stopped instance");
    say("state", &m.state(&n));
    live.step("exec in a stopped instance: not running");
    say("exec stopped", &m.exec(&n, &sh("true")));
    live.step("exec in an instance that is not there: not found");
    say("exec missing", &m.exec(&gone, &sh("true")));
    live.step("delete of an instance that is not there: not found");
    say("delete missing", &m.delete(&gone, Force::No));
    live.step("start of a stopped instance");
    say("start", &m.start(&n));
    live.step("delete of a running instance without --force: refused");
    say("delete running", &m.delete(&n, Force::No));
    live.step("query without sudo: the socket refuses a user who may not use it");
    say("denied", &machines(live, false).state(&n));
    live.step("stop before the delete");
    say("stop", &m.stop(&n));
    live.step("delete of a stopped instance");
    say("delete", &m.delete(&n, Force::No));
    live.step("query of the deleted instance: not found");
    say("state after", &m.state(&n));
}

fn write(file: &str, samples: &[Sample]) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples/incus/live");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(file);
    let mut text = serde_json::to_string_pretty(samples).unwrap();
    text.push('\n');
    std::fs::write(&path, text).unwrap();
    eprintln!("wrote {} samples to {}", samples.len(), path.display());
}

#[test]
#[ignore = "records Incus live over ssh; an operator runs it on a lab host"]
fn live() {
    if std::env::var("INDUSTRY_RECORD_INCUS").as_deref() != Ok("1") {
        eprintln!("INDUSTRY_RECORD_INCUS=1 is not set: nothing recorded");
        return;
    }
    let target = std::env::var("INDUSTRY_RECORD_SSH")
        .map_err(|_| "INDUSTRY_RECORD_SSH names no ssh host".to_owned())
        .and_then(|t| SshTarget::new(&t))
        .unwrap_or_else(|e| panic!("{e}"));
    let host = target.host().to_owned();
    let user = target.user().map(str::to_owned);
    let live = Live::new(
        Names::random(),
        SshWire(target),
        Some(&host),
        user.as_deref(),
    );
    eprintln!("recording with {}", live.guard.names.name);
    live.step("incus version, the recorder's own check");
    let out = live
        .send(&incus(&["version"]), None)
        .unwrap_or_else(|e| panic!("incus version: {e}"));
    if !out.ok() {
        panic!("incus version: {}", out.failure());
    }
    version_ok(&String::from_utf8_lossy(&out.stdout)).unwrap_or_else(|e| panic!("{e}"));
    let clean = Cleanup(&live);
    record(&live);
    write("recorded.json", &live.kept.borrow());
    write("denied.json", &live.denied.borrow());
    drop(clean);
}

mod guards {
    use super::*;

    fn names() -> Names {
        Names::new("0a1b2c3d")
    }

    fn line(s: &str) -> Vec<String> {
        s.split(' ').map(str::to_owned).collect()
    }

    /// A wire that sends nothing: it keeps each line, and answers `list` with
    /// what is left.
    struct Fake {
        lines: RefCell<Vec<Vec<String>>>,
        left: String,
    }

    impl Fake {
        fn new(left: &str) -> Fake {
            Fake {
                lines: RefCell::new(Vec::new()),
                left: left.to_owned(),
            }
        }
    }

    impl Wire for Fake {
        fn run(&self, argv: &[String], _: Option<&[u8]>, _: bool) -> io::Result<Output> {
            self.lines.borrow_mut().push(argv.to_vec());
            let stdout = if argv[1] == "list" {
                self.left.clone().into_bytes()
            } else {
                Vec::new()
            };
            Ok(Output {
                status: Some(0),
                stdout,
                stderr: String::new(),
                stderr_bytes: 0,
            })
        }
    }

    #[test]
    fn names_are_the_recorder_s_and_random() {
        let (a, b) = (Names::random(), Names::random());
        assert_ne!(a.name, b.name);
        for n in [&a.name, &a.gone] {
            assert!(n.starts_with(PREFIX), "{n}");
            assert!(n.len() > PREFIX.len() + 7, "{n}");
            assert!(MachineName::new(n).is_ok(), "{n}");
        }
        assert!(a.gone.starts_with(&a.name));
    }

    /// Guard 1.
    #[test]
    fn a_line_naming_another_instance_is_refused() {
        let g = Guard::new(names());
        for ok in [
            "incus info industry-record-0a1b2c3d",
            "incus exec industry-record-0a1b2c3d -- true",
            "incus exec industry-record-0a1b2c3d-gone -- true",
            "incus query /1.0/instances/industry-record-0a1b2c3d/state",
            "incus config set industry-record-0a1b2c3d user.industry.hold x",
            "incus delete --force industry-record-0a1b2c3d",
        ] {
            assert_eq!(g.check(&line(ok)), Ok(()), "{ok}");
        }
        for refused in [
            "incus info acme-web",
            "incus exec industry-record-0a1b2c3e -- true",
            "incus exec industry-record- -- true",
            "incus exec industry-record-0a1b2c3d --project other -- true",
            "incus exec industry-record-0a1b2c3d --target other -- true",
            "incus exec industry-record-0a1b2c3d true",
            "incus stop --force acme-web",
            "incus delete industry-check",
            "incus delete --force workshop",
            "incus query /1.0/instances/acme-web/state",
            "incus query /1.0/instances",
            "incus config get acme-web user.industry.hold",
            "incus config set acme-web limits.cpu=1",
            "incus config device set acme-web eth0 security.port_isolation=true",
            "incus list",
            "incus list --format csv -c n ^industry-",
            "ssh somewhere incus info industry-record-0a1b2c3d",
            "timeout 20s incus exec industry-record-0a1b2c3d -- true",
        ] {
            assert!(g.check(&line(refused)).is_err(), "{refused}");
        }
    }

    /// Guard 1, through the adapter: the refusal comes before the wire.
    #[test]
    fn the_adapter_s_line_for_another_instance_never_reaches_the_wire() {
        let live = Live::new(names(), Fake::new(""), None, None);
        let m = machines(&live, true);
        let other = Target::Factory(MachineName::new("acme-web").unwrap());
        let r = catch_unwind(AssertUnwindSafe(|| m.state(&other)));
        assert!(r.is_err());
        assert!(live.wire.lines.borrow().is_empty());
    }

    /// Guard 2.
    #[test]
    fn one_alpine_launch_and_no_profile_network_or_storage_line() {
        let g = Guard::new(names());
        let launch = "incus launch images:alpine/3.22 industry-record-0a1b2c3d \
                      -c limits.cpu=1 -c limits.memory=512MiB \
                      --device eth0,security.port_isolation=false";
        let launch: Vec<String> = launch.split_whitespace().map(str::to_owned).collect();
        for refused in [
            "incus launch images:debian/13 industry-record-0a1b2c3d",
            "incus launch images:alpine/3.22 industry-record-0a1b2c3d-gone",
            "incus launch images:alpine/3.22 industry-record-0a1b2c3d -p other",
            "incus launch images:alpine/3.22 industry-record-0a1b2c3d --storage default",
            "incus launch images:alpine/3.22 industry-record-0a1b2c3d --network incusbr0",
            "incus launch images:alpine/3.22 industry-record-0a1b2c3d -c security.privileged=true",
            "incus launch images:alpine/3.22 industry-record-0a1b2c3d --device eth0,ipv4.address=192.0.2.9",
            "incus init images:alpine/3.22 industry-record-0a1b2c3d",
            "incus copy industry-record-0a1b2c3d industry-record-0a1b2c3d-gone",
            "incus profile create industry-record-0a1b2c3d",
            "incus profile edit default",
            "incus profile device add default eth0 nic network=incusbr0 name=eth0",
            "incus profile delete default",
            "incus network create incusbr0",
            "incus network set incusbr0 raw.dnsmasq=x",
            "incus network delete incusbr0",
            "incus storage create default dir",
            "incus storage edit default",
            "incus storage delete default",
            "incus config device override industry-record-0a1b2c3d eth0 ipv4.address=192.0.2.9",
            "incus config device add industry-record-0a1b2c3d disk disk source=/ path=/host",
        ] {
            assert!(g.check(&line(refused)).is_err(), "{refused}");
        }
        assert_eq!(g.check(&launch), Ok(()));
        assert!(g.check(&launch).is_err(), "a second launch");
    }

    /// Guard 3.
    #[test]
    fn below_the_least_nothing_is_recorded() {
        let v =
            |c: &str, s: &str| version_ok(&format!("Client version: {c}\nServer version: {s}\n"));
        assert_eq!(v("7.7", "7.7"), Ok(()));
        assert_eq!(v("7.10", "8.0"), Ok(()));
        assert!(v("7.6", "7.7").is_err());
        assert!(v("7.7", "7.6").is_err());
        assert!(v("7.7", "6.20").is_err());
        assert!(v("7.7", "unreachable").is_err());
        assert!(version_ok("Client version: 7.7\n").is_err(), "no server");
        assert!(version_ok("sudo: a password is required").is_err());
    }

    /// Guard 4.
    #[test]
    fn the_cleanup_runs_on_a_failure_and_checks_nothing_is_left() {
        let live = Live::new(names(), Fake::new(""), None, None);
        let r = catch_unwind(AssertUnwindSafe(|| {
            let _clean = Cleanup(&live);
            panic!("a recording that failed");
        }));
        assert!(r.is_err());
        let lines = live.wire.lines.borrow();
        let lines: Vec<String> = lines.iter().map(|l| l.join(" ")).collect();
        assert_eq!(
            lines,
            [
                "incus stop --force industry-record-0a1b2c3d",
                "incus delete industry-record-0a1b2c3d",
                "incus list --format csv -c n ^industry-record-",
            ]
        );
        assert!(live.kept.borrow().is_empty(), "the cleanup is not recorded");
    }

    #[test]
    fn the_cleanup_fails_loudly_when_an_instance_is_left() {
        let live = Live::new(names(), Fake::new("industry-record-0a1b2c3d\n"), None, None);
        let r = catch_unwind(AssertUnwindSafe(|| drop(Cleanup(&live))));
        let e = r.unwrap_err();
        let said = e.downcast_ref::<String>().unwrap();
        assert!(said.contains("LEFT ON THE HOST"), "{said}");
        assert!(said.contains("industry-record-0a1b2c3d"), "{said}");
    }

    /// Guard 5.
    #[test]
    fn no_admin_daemon_server_config_or_upgrade_line() {
        let g = Guard::new(names());
        for refused in [
            "incus admin init --preseed",
            "incus admin shutdown",
            "incus admin recover",
            "incus admin os system update",
            "incus restart industry-record-0a1b2c3d",
            "incus config set core.https_address :8443",
            "incus config set industry-record-0a1b2c3d security.privileged=true",
            "incus config unset core.https_address",
            "incus config edit industry-record-0a1b2c3d",
            "incus remote add x 192.0.2.9",
            "incus image delete x",
            "incus cluster list",
            "incus project create x",
            "incus upgrade",
            "systemctl restart incus",
        ] {
            assert!(g.check(&line(refused)).is_err(), "{refused}");
        }
    }

    /// Guard 6.
    #[test]
    fn every_line_has_a_time_limit_on_the_host_and_here() {
        let t = SshTarget::new("lab-host").unwrap();
        for (l, secs) in [
            ("incus version", 60),
            (
                "incus launch images:alpine/3.22 industry-record-0a1b2c3d",
                600,
            ),
            ("incus stop --force industry-record-0a1b2c3d", 180),
            ("incus exec industry-record-0a1b2c3d -- sleep 5", 60),
        ] {
            let argv = line(l);
            assert_eq!(limit(&argv), Duration::from_secs(secs));
            let args = ssh_args(&t, true, &argv);
            assert_eq!(
                args[..5],
                ["-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "lab-host"]
            );
            assert!(
                args[5].starts_with(&format!("sudo -n timeout -k 5 {secs} 'incus' ")),
                "{}",
                args[5]
            );
        }
        let args = ssh_args(&t, false, &line("incus query /1.0/instances/x/state"));
        assert_eq!(
            args[5],
            "timeout -k 5 60 'incus' 'query' '/1.0/instances/x/state'"
        );
    }

    #[test]
    fn the_ssh_target_comes_from_the_operator_and_is_one_word() {
        assert!(SshTarget::new("ops@lab-host").is_ok());
        assert_eq!(SshTarget::new("ops@lab-host").unwrap().host(), "lab-host");
        assert_eq!(SshTarget::new("ops@lab-host").unwrap().user(), Some("ops"));
        assert_eq!(SshTarget::new("lab-host").unwrap().user(), None);
        for bad in ["", "-oProxyCommand=x", "a b", "host;rm", "$(x)"] {
            assert!(SshTarget::new(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_sample_keeps_the_input_s_length_never_the_input() {
        let live = Live::new(names(), Fake::new(""), None, None);
        live.step("put");
        let secret = b"the body of a secret";
        live.send(
            &line("incus exec industry-record-0a1b2c3d -- sh -c x"),
            Some(secret),
        )
        .unwrap();
        let kept = live.kept.borrow();
        assert_eq!(kept[0].stdin_len, Some(secret.len()));
        let json = serde_json::to_string(&*kept).unwrap();
        assert!(!json.contains("the body of a secret"));
    }

    #[test]
    fn addresses_paths_the_host_the_user_and_the_suffix_are_scrubbed() {
        let s = Scrub::new(&names(), Some("lab-host"), Some("ops"));
        let text = "{\"address\":\"203.0.113.40\",\"gw\":\"203.0.113.1\",\"again\":\"203.0.113.40\",\
                    \"v6\":\"2001:db8:ffff::5\",\"hwaddr\":\"10:66:6a:01:02:03\",\
                    \"lo\":\"127.0.0.1\",\"name\":\"industry-record-0a1b2c3d\",\
                    \"gone\":\"industry-record-0a1b2c3d-gone\",\"at\":\"lab-host\",\
                    \"p\":\"/home/someone/x\",\"dial\":\"tcp 203.0.113.7:8443\",\"v\":\"7.2\",\"q\":\"/1.0/instances\",\
                    \"by\":\"ops\",\"verb\":\"stops\",\"ll\":\"fe80::216:3eff:fe12:3456\"}";
        let out = s.text(text);
        for gone in [
            "203.0.113",
            "ffff",
            "10:66:6a",
            "0a1b2c3d",
            "lab-host",
            "someone",
            "\"ops\"",
            "fe80::216",
        ] {
            assert!(!out.contains(gone), "{gone} in {out}");
        }
        for kept in [
            "\"192.0.2.1\"",
            "\"192.0.2.2\"",
            "\"again\":\"192.0.2.1\"",
            "2001:db8::3",
            "00:16:3e:00:00:04",
            "127.0.0.1",
            "\"industry-record-x\"",
            "\"industry-record-x-gone\"",
            "<host>",
            "/home/<user>/x",
            "\"7.2\"",
            "/1.0/instances",
            "tcp 192.0.2.5:8443",
            "\"by\":\"<user>\"",
            "\"verb\":\"stops\"",
            "\"ll\":\"fe80::6\"",
        ] {
            assert!(out.contains(kept), "{kept} not in {out}");
        }
    }
}
