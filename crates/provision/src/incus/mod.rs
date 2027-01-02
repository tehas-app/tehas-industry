//! The Incus adapter of the machine port: the one module that knows Incus.
//! `argv` writes its command lines, `classify` reads its answers, and
//! `transport` carries them. `factory` runs a factory's own command as its
//! user: the factory API's `Backend` over Incus. The bounds are kept here
//! (R6): the bound on a question for asks and inputs, a run's own bound
//! for a run in a machine, the bound its caller gives for a pull, behind
//! `timeout` on the host, and for each other write that streams, such as
//! a launch or a push, a bound of its own from the port's
//! `machines::call_bounds`, which a fault for no answer names.
//!
//! A fault is worded as today's caller words it: the operation in front
//! (`the hold note: incus config set`, `incus start`, `read limits.cpu of
//! a`), then what ended the command. A write made the way today's steps
//! make it streams its output and keeps no standard error, so its failure
//! reads `Refused(Invalid)` with the exit alone, as a step of today reads
//! it.

pub(crate) mod argv;
mod classify;
pub(crate) mod factory;
#[cfg(feature = "fakes")]
pub(crate) mod guest;
pub(crate) mod transport;

use std::net::Ipv4Addr;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::create::{BOOT_PAUSE, Boot as BootSeen, Runner, TIMED_OUT, boot_state};
use crate::machines::{
    Boot, Bound, Bridge, BridgeProbe, BridgeSpec, CpuLimit, Did, Ended, Fault, Force,
    GUEST_KILL_AFTER, Got, GuestFile, GuestPath, HostCommand, HostPath, Ids, Invalid, Keep, Lease,
    Limits, MachineHost, MachineName, MachineSpec, MachineState, Machines, MemoryLimit, NameSuffix,
    Nic, Note, Op, OwnNic, Pool, Presence, ProgramName, PutFile, Ran, Reach, Refusal, RootDisk,
    Run, Said, Secret, Sent, Service, Size, Status, Target, UserName, Version,
};
use crate::machines::{
    DELETE_BOUND, LAUNCH_BOUND, NIC_BOUND, PROBE_LAUNCH_BOUND, PROGRAM_MOVE_BOUND,
    PROGRAM_PUSH_BOUND, PUSH_BOUND, RESIZE_BOUND, SHOW_BOUND, SHUTDOWN, STOP_BOUND, WriteBound,
    put_bound,
};
use argv::{Line, PROGRAM};
use factory::Output;
use transport::{How, OverRunner, Transport};

/// The most bytes a guest `cat` may answer on either output stream. The
/// files read this way are written by the factory's own parts and capped
/// at their writers: the view-list file at 64 KiB, the milestone files at
/// a few hundred bytes. The read takes one byte past this at most from
/// either end and stops the command there: an end past the cap is named
/// and refused as one that does not read, rather than taken into the
/// host's memory.
const READ_MAX: usize = 1024 * 1024;

/// How a caller of today words a failure of one operation: in front of an
/// error that kept the command from answering (`io`), and in front of an
/// answer that failed or did not read (`exit`).
#[derive(Default)]
struct What {
    io: Option<String>,
    exit: Option<String>,
}

impl What {
    fn none() -> What {
        What::default()
    }

    fn both(w: String) -> What {
        What {
            io: Some(w.clone()),
            exit: Some(w),
        }
    }

    fn exit(w: String) -> What {
        What {
            io: None,
            exit: Some(w),
        }
    }

    fn failed(&self, out: &Output) -> Fault {
        classify::failed(out, self.exit.as_deref())
    }

    fn unread(&self, op: Op, why: &str) -> Fault {
        Fault::Unread {
            op,
            why: Said::about(self.exit.as_deref(), why),
        }
    }
}

/// The hold note's words, as `hold` says them.
fn note_what(m: &MachineName, n: Note, verb: &str) -> What {
    match n {
        Note::Annex => What::both(format!(
            "whose container {} is: {PROGRAM} config {verb}",
            m.as_str()
        )),
        Note::Hold => What::both(format!("the hold note: {PROGRAM} config {verb}")),
        Note::Drain if verb == "get" => What::none(),
        Note::Drain => What::both(format!(
            "the drain's mark on {} was not changed",
            m.as_str()
        )),
        Note::Install => What::both(format!(
            "the record of the install: {PROGRAM} config {verb}"
        )),
    }
}

fn invalid(text: &str) -> Fault {
    Fault::Refused(Refusal::Invalid, Said::new(text))
}

/// A step on a factory's files in `t` that waited for another one until its
/// own time was nearly over.
fn held(t: &Target) -> Fault {
    Fault::Refused(
        Refusal::Held,
        Said::new(&format!(
            "another step on these files has not ended on {}",
            t.name()
        )),
    )
}

/// A run that was refused in `t` while a `tehas setup` is at work there.
fn setup_at_work(t: &Target) -> Fault {
    Fault::Refused(
        Refusal::Setup,
        Said::new(&format!(
            "a `tehas setup` that an earlier run began is still at work in {}",
            t.name()
        )),
    )
}

/// A write's lack of an answer names the bound it was carried within by the
/// write it is for, as the fake world's `times_out` does.
fn named(f: Fault, b: WriteBound) -> Fault {
    match f {
        Fault::NoAnswer {
            op,
            bound,
            sent,
            said,
        } => Fault::NoAnswer {
            op,
            bound,
            sent,
            said: Said::about(said.what(), &b.named(said.text())),
        },
        f => f,
    }
}

/// How a run is carried, from what it keeps, its input and its bound.
fn how(run: &Run, fed: bool) -> Result<How, Fault> {
    let ask = |d: Duration, within: How, plain: How| {
        if d == crate::create::ASK_BOUND {
            plain
        } else {
            within
        }
    };
    let Bound::Within(d) = run.within;
    match (fed, run.keep) {
        (true, Keep::FirstLine) => Ok(ask(d, How::InputWithin(d), How::Input)),
        (false, Keep::FirstLine) => Ok(ask(d, How::AskWithin(d), How::Ask)),
        (false, Keep::UpTo(cap)) => Ok(How::AskUpTo(d, cap)),
        (false, Keep::Stream) => Ok(How::RunWithin(d)),
        (false, Keep::LastLine) => Ok(How::RunLastErrorWithin(d)),
        _ => Err(invalid(
            "a run that streams, keeps its last line or is read to a bound takes no input",
        )),
    }
}

/// The machine port over Incus, on a transport. `project` names the
/// project every machine line carries, when the run has one; the argv
/// owner writes the flag ([`argv::Project`]).
pub struct IncusMachines<T: Transport> {
    t: T,
    project: argv::Project,
}

/// The port over a runner: each line goes to the `Runner` method the
/// caller asked before the port, so a test's runner that answers command
/// lines answers the adapter's. A binary passes [`transport::Local`] in.
pub fn over_runner<R: Runner + ?Sized>(r: &R) -> IncusMachines<OverRunner<'_, R>> {
    // The runner's project comes along: a run reads one project and not
    // two, the port's lines and the two host lines agree.
    IncusMachines::new(OverRunner(r)).with_project(r.project().map(str::to_owned))
}

impl<T: Transport> IncusMachines<T> {
    pub fn new(t: T) -> IncusMachines<T> {
        IncusMachines {
            t,
            project: argv::Project::default(),
        }
    }

    /// Ask as the project `name` names: every machine line carries it, so
    /// a host whose client selected another project still reads
    /// industry's machines. None, the default, asks as today: the lines
    /// name no project and the client's own selection answers.
    pub fn with_project(mut self, name: Option<String>) -> IncusMachines<T> {
        self.project = argv::Project::new(name);
        self
    }

    /// The transport, for a test that reads what it was asked.
    pub fn transport(&self) -> &T {
        &self.t
    }

    /// `line`'s answer, whatever its status.
    fn answer(
        &self,
        op: Op,
        what: &What,
        line: &Line,
        stdin: Option<&[u8]>,
        how: How,
    ) -> Got<Output> {
        self.t
            .call(line, stdin, how)
            .map_err(|e| classify::io(op, &e, how.bound(), what.io.as_deref()))
    }

    fn ask(&self, op: Op, what: &What, line: &Line) -> Got<Output> {
        self.answer(op, what, line, None, How::Ask)
    }

    /// `line`'s answer when it exited 0.
    fn must(
        &self,
        op: Op,
        what: &What,
        line: &Line,
        stdin: Option<&Secret>,
        how: How,
    ) -> Got<Output> {
        let out = self.answer(op, what, line, stdin.map(|s| s.expose().as_bytes()), how)?;
        if out.ok() {
            Ok(out)
        } else {
            Err(what.failed(&out))
        }
    }

    fn done(&self, op: Op, what: &What, line: &Line, how: How) -> Did {
        self.must(op, what, line, None, how).map(|_| ())
    }

    /// A write that may wait in `t` for another step on the same files.
    fn write_alone(&self, t: &Target, alone: bool, out: Got<Output>) -> Did {
        let out = out?;
        match out.status {
            Some(0) => Ok(()),
            Some(argv::HELD) if alone => Err(held(t)),
            Some(c) if alone && TIMED_OUT.contains(&c) => Err(Fault::Refused(
                Refusal::Invalid,
                Said::new("ended by its limit"),
            )),
            _ => Err(What::none().failed(&out)),
        }
    }

    /// A write that streams, within a bound of its own.
    fn write(&self, op: Op, line: &Line, b: WriteBound) -> Did {
        let how = How::RunWithin(b.within);
        self.done(op, &What::none(), line, how)
            .map_err(|f| named(f, b))
    }

    /// A run in a machine: a guest that exits non-zero is an answer, Incus
    /// refusing the exec is not.
    fn ran(
        &self,
        op: Op,
        t: &Target,
        line: Option<Line>,
        run: &Run,
        input: Option<&[u8]>,
    ) -> Got<Ran> {
        let line = line.ok_or_else(|| invalid("a limit in the machine is at least one second"))?;
        let how = how(run, input.is_some())?;
        let what = What::none();
        let out = self.answer(op, &what, &line, input, how)?;
        if let Some(fault) = classify::exec_refused(&out, None) {
            return Err(fault);
        }
        if run.alone && out.status == Some(argv::HELD) {
            return Err(held(t));
        }
        if run.setup.is_some() && out.status == Some(argv::SETUP_HELD) {
            return Err(setup_at_work(t));
        }
        let ended = match out.status {
            Some(c) if run.guest_limit.is_some() && TIMED_OUT.contains(&c) => Ended::GuestLimit,
            Some(c) => Ended::Exit(c),
            None => Ended::Signal,
        };
        Ok(Ran {
            ended,
            stdout: out.stdout,
            said: out.stderr,
        })
    }

    /// A question asked in a machine as root, whatever it answered, unless
    /// Incus refused the exec.
    fn root_ask(&self, op: Op, what: &What, line: &Line) -> Got<Output> {
        let out = self.ask(op, what, line)?;
        if let Some(fault) = classify::exec_refused(&out, what.exit.as_deref()) {
            return Err(fault);
        }
        Ok(out)
    }

    /// A question asked in a machine as root, read no further than one
    /// byte past `cap` on either end: an end past the cap is named and
    /// refused as one that does not read, and the command is already
    /// stopped.
    fn root_ask_capped(&self, op: Op, what: &What, line: &Line, cap: usize) -> Got<Output> {
        let out = self
            .t
            .ask_capped(line, cap)
            .map_err(|e| classify::io(op, &e, How::Ask.bound(), what.io.as_deref()))?;
        if out.stdout.len() > cap {
            return Err(what.unread(
                op,
                &format!(
                    "the guest answered {} bytes, more than the {cap} a file may be",
                    out.stdout.len()
                ),
            ));
        }
        let seen = out.stderr_bytes.max(out.stderr.len());
        if seen > cap {
            return Err(what.unread(
                op,
                &format!(
                    "the guest wrote {} bytes to standard error, more than the {cap} a stream may be",
                    seen
                ),
            ));
        }
        if let Some(fault) = classify::exec_refused(&out, what.exit.as_deref()) {
            return Err(fault);
        }
        Ok(out)
    }

    /// A device setting: None only when Incus says the machine has no
    /// device of its own; any other failure is a fault, never "not set".
    fn device(&self, n: &str, key: &str) -> Got<Option<String>> {
        self.setting(Op::Nic, &argv::device_get(&self.project, n, key))
    }

    /// The setting of a device that `line` asks for, or none where the machine
    /// has no such device of its own.
    fn setting(&self, op: Op, line: &Line) -> Got<Option<String>> {
        let what = What::none();
        let out = self.ask(op, &what, line)?;
        if out.ok() {
            return Ok(Some(classify::line(&out.stdout)));
        }
        if classify::no_device(&out) {
            return Ok(None);
        }
        Err(what.failed(&out))
    }

    fn state_doc(&self, op: Op, what: &What, n: &str) -> Got<Option<classify::State>> {
        let out = self.ask(op, what, &argv::state(&self.project, n))?;
        if !out.ok() {
            // Only Incus's own line for the instance's absence says the
            // machine is not there. Any other failure faults, so a foreign
            // "not found" such as a missing project is never read as
            // Missing.
            return if classify::state_absent(&out) {
                Ok(None)
            } else {
                Err(what.failed(&out))
            };
        }
        classify::parse_state(&out.stdout)
            .map(Some)
            .map_err(|e| what.unread(op, &e))
    }

    fn verb(&self, op: Op, line: &Line, verb: &str) -> Did {
        let what = What::exit(format!("{PROGRAM} {verb}"));
        let out = self.ask(op, &what, line)?;
        if out.ok() || classify::already(&out) {
            return Ok(());
        }
        Err(what.failed(&out))
    }
}

fn state_what() -> What {
    What::exit("the machine's state".to_owned())
}

impl<T: Transport> MachineState for IncusMachines<T> {
    fn state(&self, t: &Target) -> Got<Presence> {
        let what = state_what();
        match self.state_doc(Op::State, &what, t.name())? {
            None => Ok(Presence::Missing),
            Some(doc) => doc.presence().map_err(|e| what.unread(Op::State, &e)),
        }
    }

    fn exists(&self, t: &Target) -> Got<bool> {
        let out = self.ask(
            Op::State,
            &What::none(),
            &argv::exists(&self.project, t.name()),
        )?;
        if !out.ok() {
            return Err(classify::list_failed(&out));
        }
        Ok(!String::from_utf8_lossy(&out.stdout).trim().is_empty())
    }

    fn status(&self, t: &Target) -> Got<Status> {
        let what = state_what();
        match self.state_doc(Op::State, &what, t.name())? {
            None => Ok(Status::Missing),
            Some(doc) => doc
                .status()
                .ok_or_else(|| what.unread(Op::State, "the state names no status")),
        }
    }
}

impl<T: Transport> Machines for IncusMachines<T> {
    fn launch(&self, t: &Target, spec: &MachineSpec) -> Did {
        let n = t.name();
        let what = What::none();
        // As today's step: asked first, and launched only when not there.
        if self
            .ask(Op::Launch, &what, &argv::info(&self.project, n))?
            .ok()
        {
            return Err(Fault::Refused(
                Refusal::Exists,
                Said::new(&format!("{n} is there already")),
            ));
        }
        self.write(
            Op::Launch,
            &argv::launch(&self.project, n, spec),
            LAUNCH_BOUND,
        )
    }

    fn start(&self, t: &Target) -> Did {
        self.verb(Op::Start, &argv::start(&self.project, t.name()), "start")
    }

    fn stop(&self, t: &Target) -> Did {
        self.verb(Op::Stop, &argv::stop(&self.project, t.name()), "stop")
    }

    fn delete(&self, t: &Target, force: Force) -> Did {
        let what = What::exit(format!("{PROGRAM} delete"));
        self.done(
            Op::Delete,
            &what,
            &argv::delete(&self.project, t.name(), force),
            How::AskWithin(DELETE_BOUND.within),
        )
        .map_err(|f| named(f, DELETE_BOUND))
    }

    fn wait_booted(&self, t: &Target, limit: Duration, seen: &mut dyn FnMut(&str)) -> Got<Boot> {
        let n = t.name();
        let line = argv::boot(&self.project, n);
        // An ask that could not be answered at all ends the wait: asking
        // again would wait as long.
        let what = What {
            io: Some(n.to_owned()),
            exit: None,
        };
        let mut spent = Duration::ZERO;
        let mut last = String::new();
        loop {
            let began = Instant::now();
            let out = self.ask(Op::WaitBooted, &what, &line)?;
            let state = match boot_state(&out) {
                BootSeen::Done => return Ok(Boot::Running),
                BootSeen::Degraded => return Ok(Boot::Degraded),
                BootSeen::Waiting(state) => state,
            };
            if state != last {
                seen(&state);
                last = state;
            }
            spent += began.elapsed() + BOOT_PAUSE;
            if spent >= limit {
                return Err(Fault::NoAnswer {
                    op: Op::WaitBooted,
                    bound: limit,
                    sent: Sent::No,
                    said: Said::new(&format!(
                        "container {n} has not booted after {} seconds, last state: {last}; \
                         `{PROGRAM} exec {n} -- systemctl list-jobs` shows what it waits for",
                        limit.as_secs(),
                    )),
                });
            }
            self.t.pause(BOOT_PAUSE);
        }
    }

    fn limits(&self, t: &Target) -> Got<Limits> {
        let n = t.name();
        let read = |key: &str| -> Got<(String, What)> {
            let what = What::both(format!("read {key} of {n}"));
            let out = self.must(
                Op::Size,
                &what,
                &argv::config_get(&self.project, n, key),
                None,
                How::Ask,
            )?;
            Ok((classify::line(&out.stdout), what))
        };
        let (cpu, cpu_what) = read(argv::CPU_KEY)?;
        let (memory, memory_what) = read(argv::MEMORY_KEY)?;
        let cpu = CpuLimit::parse(&cpu)
            .ok_or_else(|| cpu_what.unread(Op::Size, &format!("{cpu:?} is not a CPU limit")))?;
        let memory = MemoryLimit::parse(&memory).ok_or_else(|| {
            memory_what.unread(Op::Size, &format!("{memory:?} is not a memory limit"))
        })?;
        Ok(Limits { cpu, memory })
    }

    fn resize(&self, t: &Target, to: Size) -> Did {
        let line = argv::resize(&self.project, t.name(), to);
        self.write(Op::Resize, &line, RESIZE_BOUND)
    }

    fn nic(&self, t: &Target) -> Got<Option<Nic>> {
        let n = t.name();
        let Some(isolated) = self.device(n, argv::ISOLATION_KEY)? else {
            return Ok(None);
        };
        let ipv4 = match self.device(n, argv::ADDRESS_KEY)?.filter(|a| !a.is_empty()) {
            None => None,
            Some(a) => Some(a.parse::<Ipv4Addr>().map_err(|_| Fault::Unread {
                op: Op::Nic,
                why: Said::new(&format!("{} is {a:?}", argv::ADDRESS_KEY)),
            })?),
        };
        let filtered = self.device(n, argv::FILTERING_KEY)?;
        Ok(Some(Nic {
            port_isolated: isolated == "true",
            ipv4,
            ipv4_filtered: filtered.as_deref() == Some("true"),
        }))
    }

    fn set_nic(&self, t: &Target, nic: &Nic) -> Got<OwnNic> {
        let n = t.name();
        let what = What::none();
        // As today's step: a machine made before isolation, or by hand, has
        // its profile's device until it is overridden; any failure of the
        // ask overrides, and the override says what is wrong.
        let line = argv::device_get(&self.project, n, argv::ISOLATION_KEY);
        let was = if self.ask(Op::SetNic, &what, &line)?.ok() {
            OwnNic::Had
        } else {
            let line = argv::device_override(&self.project, n, nic);
            self.write(Op::SetNic, &line, NIC_BOUND)?;
            OwnNic::Made
        };
        self.write(
            Op::SetNic,
            &argv::device_set(&self.project, n, nic),
            NIC_BOUND,
        )?;
        Ok(was)
    }

    fn show(&self, t: &Target, from: &HostPath, at: &GuestPath) -> Did {
        let (p, n) = (&self.project, t.name());
        // One that was cut off here is finished by the next call. A device that
        // is not as it is to be goes too.
        let source = argv::shown_get(p, n, argv::SHOWN_FROM);
        if self.setting(Op::Shown, &source)?.is_some() {
            self.write(Op::Show, &argv::shown_remove(p, n), SHOW_BOUND)?;
        }
        self.write(Op::Show, &argv::shown_add(p, n, from, at), SHOW_BOUND)
    }

    fn shown(&self, t: &Target) -> Got<Option<(HostPath, GuestPath)>> {
        let has = |key| self.setting(Op::Shown, &argv::shown_get(&self.project, t.name(), key));
        let (Some(from), Some(at)) = (has(argv::SHOWN_FROM)?, has(argv::SHOWN_AT)?) else {
            return Ok(None);
        };
        // As a person may have set it.
        if has(argv::SHOWN_READONLY)?.as_deref() != Some("true") {
            return Ok(None);
        }
        let unread = |e: Invalid| Fault::Unread {
            op: Op::Shown,
            why: Said::new(&e.to_string()),
        };
        let from = HostPath::new(Path::new(&from)).map_err(unread)?;
        Ok(Some((from, GuestPath::new(&at).map_err(unread)?)))
    }

    fn leases(&self) -> Got<Vec<Lease>> {
        let what = What::exit(format!("{PROGRAM} network list-leases"));
        let line = argv::leases(&self.project);
        let out = self.must(Op::Leases, &what, &line, None, How::Ask)?;
        classify::leases(&out.stdout).map_err(|e| what.unread(Op::Leases, &e))
    }

    fn stop_hard(&self, t: &Target) -> Did {
        let n = t.name();
        let clean = argv::stop_within(&self.project, n, SHUTDOWN.as_secs());
        if self.write(Op::Stop, &clean, STOP_BOUND).is_ok() {
            return Ok(());
        }
        let line = argv::stop_forced(&self.project, n);
        // Asked, as what it says is read: it may have stopped by itself since.
        let how = How::AskWithin(STOP_BOUND.within);
        let what = What::exit(format!("{PROGRAM} stop --force"));
        let out = self.answer(Op::Stop, &what, &line, None, how)?;
        if out.ok() || classify::already(&out) {
            return Ok(());
        }
        Err(what.failed(&out))
    }

    fn unplug(&self, t: &Target) -> Got<bool> {
        let n = t.name();
        let kind = self.device(n, argv::DEVICE_KIND)?;
        if kind.as_deref() == Some(argv::NO_DEVICE) {
            return Ok(false);
        }
        // With its own card out it has the profile's, until the next line. One
        // that was cut off here is finished by the next call.
        if kind.is_some() {
            let line = argv::device_remove(&self.project, n);
            self.write(Op::SetNic, &line, NIC_BOUND)?;
        }
        let line = argv::device_none(&self.project, n);
        self.write(Op::SetNic, &line, NIC_BOUND)?;
        Ok(true)
    }

    fn plug_in(&self, t: &Target) -> Got<bool> {
        let n = t.name();
        if self.device(n, argv::DEVICE_KIND)?.as_deref() != Some(argv::NO_DEVICE) {
            return Ok(false);
        }
        let line = argv::device_remove(&self.project, n);
        self.write(Op::SetNic, &line, NIC_BOUND)?;
        Ok(true)
    }

    fn annexes(&self) -> Got<Vec<Service>> {
        let out = self.ask(Op::State, &What::none(), &argv::annexes(&self.project))?;
        if !out.ok() {
            return Err(classify::list_failed(&out));
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.trim().split_once(','))
            .filter_map(|(name, mark)| Service::launched_for(name, mark))
            .collect())
    }

    fn note(&self, m: &MachineName, n: Note) -> Got<Option<String>> {
        let what = note_what(m, n, "get");
        let line = argv::note_get(&self.project, m.as_str(), n);
        let out = self.must(Op::Note, &what, &line, None, How::Ask)?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Ok((!text.is_empty()).then_some(text))
    }

    fn set_note(&self, m: &MachineName, n: Note, text: &str) -> Did {
        // A value that starts with `-` would be read as a flag.
        if text.is_empty() || text.starts_with('-') || text.contains(['\n', '\r', '\0']) {
            return Err(invalid(
                "a note is one line, not empty, not starting with -",
            ));
        }
        let what = note_what(m, n, "set");
        let line = argv::note_set(&self.project, m.as_str(), n, text);
        self.done(Op::SetNote, &what, &line, How::Ask)
    }

    fn clear_note(&self, m: &MachineName, n: Note) -> Did {
        let what = note_what(m, n, "unset");
        let line = argv::note_unset(&self.project, m.as_str(), n);
        self.done(Op::ClearNote, &what, &line, How::Ask)
    }

    fn exec(&self, t: &Target, run: &Run) -> Got<Ran> {
        let input = run.stdin.as_ref().map(|s| s.expose().as_bytes());
        self.ran(
            Op::Exec,
            t,
            argv::exec(&self.project, t.name(), run),
            run,
            input,
        )
    }

    fn exec_with(&self, t: &Target, run: &Run, input: &[u8]) -> Got<Ran> {
        if run.stdin.is_some() {
            return Err(invalid("a run is given one input"));
        }
        self.ran(
            Op::Exec,
            t,
            argv::exec(&self.project, t.name(), run),
            run,
            Some(input),
        )
    }

    fn run_fed(&self, feed: &HostCommand, t: &Target, run: &Run) -> Got<Ran> {
        if run.stdin.is_some() {
            return Err(invalid("a fed run takes its input from its feed"));
        }
        self.ran(
            Op::RunFed,
            t,
            argv::run_fed(&self.project, feed, t.name(), run),
            run,
            None,
        )
    }

    fn push(&self, t: &Target, from: &HostPath, to: &GuestFile, tree: bool) -> Did {
        let line = argv::push(&self.project, t.name(), from, to, tree)
            .ok_or_else(|| invalid("a push is root's, or a user's with a mode"))?;
        let how = How::RunWithin(PUSH_BOUND.within);
        let out = self.answer(Op::Push, &What::none(), &line, None, how);
        let out = out.map_err(|f| named(f, PUSH_BOUND))?;
        if to.after_setup && out.status == Some(argv::SETUP_HELD) {
            return Err(setup_at_work(t));
        }
        self.write_alone(t, to.alone, Ok(out))
    }

    fn put(&self, t: &Target, to: &PutFile, body: &Secret) -> Did {
        let line = argv::put(&self.project, t.name(), to, body.expose().len());
        let what = What::none();
        let body = Some(body.expose().as_bytes());
        let out = match put_bound(t, &to.owner) {
            Some(b) => {
                let how = How::InputWithin(b.within);
                self.answer(Op::Put, &what, &line, body, how)
                    .map_err(|f| named(f, b))
            }
            None => self.answer(Op::Put, &what, &line, body, How::Input),
        };
        self.write_alone(t, to.alone, out)
    }

    fn install_program(&self, t: &Target, from: &HostPath, name: &ProgramName) -> Did {
        let n = t.name();
        let line = argv::install_push(&self.project, n, from, name);
        self.write(Op::InstallProgram, &line, PROGRAM_PUSH_BOUND)?;
        let line = argv::install_move(&self.project, n, name);
        self.write(Op::InstallProgram, &line, PROGRAM_MOVE_BOUND)
    }

    fn read(&self, t: &Target, p: &GuestPath) -> Got<Option<Vec<u8>>> {
        let what = What::none();
        let line = argv::cat(&self.project, t.name(), p);
        let out = self.root_ask_capped(Op::Read, &what, &line, READ_MAX)?;
        if out.ok() {
            Ok(Some(out.stdout))
        } else if classify::missing_file(&out) {
            Ok(None)
        } else {
            // Incus refusing the exec was read above; this is the guest's.
            Err(classify::guest_failed(&out, None))
        }
    }

    fn remove(&self, t: &Target, p: &GuestPath) -> Did {
        let what = What::exit(format!("{PROGRAM} file delete"));
        let out = self.ask(
            Op::Remove,
            &what,
            &argv::file_delete(&self.project, t.name(), p),
        )?;
        if out.ok() || classify::file_absent(&out) {
            Ok(())
        } else {
            Err(what.failed(&out))
        }
    }

    fn remove_file(&self, t: &Target, p: &GuestPath) -> Got<bool> {
        let what = What::exit(format!("{PROGRAM} file delete"));
        let out = self.ask(
            Op::Remove,
            &what,
            &argv::file_delete_one(&self.project, t.name(), p),
        )?;
        if out.ok() {
            Ok(true)
        } else if classify::one_file_absent(&out, p) {
            Ok(false)
        } else {
            Err(classify::one_file_failed(&out, what.exit.as_deref()))
        }
    }

    fn pull(
        &self,
        t: &Target,
        from: &GuestPath,
        to: &HostPath,
        tree: bool,
        within: Duration,
    ) -> Did {
        let line = argv::pull(&self.project, t.name(), from, to, tree, within)
            .ok_or_else(|| invalid("a pull's bound is at least one second"))?;
        let what = What::none();
        // `timeout` on the host ends the call at `within`, so the run's
        // bound is the backstop behind it: `timeout`'s own TERM-to-KILL
        // grace (`GUEST_KILL_AFTER`) and the margin a run's answer is given
        // to come back (`bounds::GUEST_MARGIN`), the same two figures
        // `bounds::guest_limit` leaves between a run's limit and its bound,
        // or the bound would end the run before its timeout says its word.
        let backstop = within
            .checked_add(GUEST_KILL_AFTER + crate::bounds::GUEST_MARGIN)
            .ok_or_else(|| invalid("a pull's bound leaves no room for its kill"))?;
        let out = self.answer(Op::Pull, &what, &line, None, How::RunWithin(backstop))?;
        match out.status {
            Some(0) => Ok(()),
            Some(c) if TIMED_OUT.contains(&c) => Err(Fault::NoAnswer {
                op: Op::Pull,
                bound: within,
                sent: Sent::Maybe,
                said: Said::new(&out.failure()),
            }),
            _ => Err(what.failed(&out)),
        }
    }

    fn ids(&self, t: &Target, user: &UserName) -> Got<Ids> {
        let n = t.name();
        let u = user.as_str();
        let read = |flag: &str| -> Got<u32> {
            let what = What::exit(format!("id {flag} {u}"));
            let out = self.root_ask(Op::Ids, &what, &argv::id(&self.project, n, flag, u))?;
            if !out.ok() {
                return Err(Fault::Refused(
                    Refusal::Invalid,
                    Said::about(what.exit.as_deref(), &out.failure()),
                ));
            }
            classify::number(&out.stdout).ok_or_else(|| what.unread(Op::Ids, "not a number"))
        };
        Ok(Ids {
            uid: read("-u")?,
            gid: read("-g")?,
        })
    }

    fn root_disk(&self, m: &MachineName) -> Got<RootDisk> {
        // As the disk guard words it: the program in front of an error that
        // kept it from answering, and a failed answer as it is.
        let what = What {
            io: Some(PROGRAM.to_owned()),
            exit: None,
        };
        let line = argv::state(&self.project, m.as_str());
        let out = self.must(Op::RootDiskUsed, &what, &line, None, How::Ask)?;
        // An answer that is not text broke on its way back, as the guard has
        // always said it; a figure that does not read is the figure's.
        if std::str::from_utf8(&out.stdout).is_err() {
            return Err(Fault::Lost {
                op: Op::RootDiskUsed,
                sent: Sent::No,
                said: Said::new("not UTF-8"),
            });
        }
        classify::root_disk(&out.stdout).map_err(|e| what.unread(Op::RootDiskUsed, &e))
    }
}

impl<T: Transport> MachineHost for IncusMachines<T> {
    fn version(&self) -> Got<Option<Version>> {
        // As the preflight reads it: any failure to answer, a timeout among
        // them, is no version, and the preflight says what to install.
        match self.ask(Op::Version, &What::none(), &argv::version()) {
            Ok(out) if out.ok() => Ok(classify::version(&String::from_utf8_lossy(&out.stdout))),
            _ => Ok(None),
        }
    }

    fn project(&self) -> Got<Option<String>> {
        // As the version reads it: what the host cannot answer or show is no
        // project, and the preflight says nothing rather than guess. It can
        // refuse nothing for this: a host on a foreign project keeps working.
        match self.ask(Op::Project, &What::none(), &argv::project_list()) {
            Ok(out) if out.ok() => Ok(classify::current_project(&String::from_utf8_lossy(
                &out.stdout,
            ))),
            _ => Ok(None),
        }
    }

    fn pool(&self) -> Got<Option<Pool>> {
        let out = self.ask(Op::Pool, &What::none(), &argv::pool_show())?;
        Ok(out.ok().then(|| Pool {
            name: "default".to_owned(),
        }))
    }

    fn pool_source(&self, pool: &Pool) -> Got<String> {
        // As the disk guard words it: what it asked in front of each
        // failure, and the program again in front of an error that kept it
        // from answering.
        let asked = format!("{PROGRAM} storage get {} source", pool.name);
        let what = What {
            io: Some(format!("{asked}: {PROGRAM}")),
            exit: Some(asked),
        };
        let line = argv::pool_source(&pool.name);
        let out = self.must(Op::PoolSource, &what, &line, None, How::Ask)?;
        let text =
            String::from_utf8(out.stdout).map_err(|_| what.unread(Op::PoolSource, "not UTF-8"))?;
        match text.trim() {
            "" => Err(what.unread(Op::PoolSource, "no path")),
            source => Ok(source.to_owned()),
        }
    }

    fn init_storage(&self) -> Did {
        let preseed = Secret::new(argv::PRESEED);
        let line = argv::init_storage();
        self.must(
            Op::InitStorage,
            &What::none(),
            &line,
            Some(&preseed),
            How::Input,
        )
        .map(|_| ())
    }

    fn bridge(&self) -> Got<Option<Bridge>> {
        let what = What::none();
        // As init asked it: a bridge the host cannot show, for any reason,
        // is made, and the create says what is wrong.
        let shown = self.ask(Op::Bridge, &what, &argv::bridge_show());
        if !shown.is_ok_and(|o| o.ok()) {
            return Ok(None);
        }
        let line = argv::bridge_get(argv::ADDRESS_KEY);
        let out = self.must(Op::Bridge, &what, &line, None, How::Ask)?;
        let at = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Ok(Some(match classify::address(&at) {
            Some((ip, prefix)) => Bridge::At(ip, prefix),
            None => Bridge::Other(at),
        }))
    }

    fn bridge_names(&self, at: Ipv4Addr) -> Got<Option<NameSuffix>> {
        let line = argv::bridge_get(argv::DNSMASQ_KEY);
        let out = self.must(Op::BridgeNames, &What::none(), &line, None, How::Ask)?;
        Ok(classify::names(&String::from_utf8_lossy(&out.stdout), at))
    }

    fn create_bridge(&self, spec: &BridgeSpec) -> Did {
        let line = argv::bridge_create(spec);
        self.done(Op::CreateBridge, &What::none(), &line, How::Ask)
    }

    fn set_bridge_names(&self, suffix: &NameSuffix, at: Ipv4Addr) -> Did {
        let line = argv::bridge_names(suffix, at);
        self.done(Op::SetBridgeNames, &What::none(), &line, How::Ask)
    }

    fn profile_on_bridge(&self) -> Got<bool> {
        let out = self.ask(
            Op::ProfileOnBridge,
            &What::none(),
            &argv::profile_get(&self.project),
        )?;
        Ok(out.ok())
    }

    fn attach_profile(&self) -> Did {
        let line = argv::profile_add(&self.project);
        self.done(Op::AttachProfile, &What::none(), &line, How::Ask)
    }
}

impl<T: Transport> BridgeProbe for IncusMachines<T> {
    fn reach(&self, targets: &[Reach]) -> Got<Vec<(Reach, bool)>> {
        let probed = self.probe(targets);
        // Removed whatever the probe found, as today.
        let _ = self.ask(Op::Reach, &What::none(), &argv::probe_delete(&self.project));
        probed
    }
}

impl<T: Transport> IncusMachines<T> {
    fn probe(&self, targets: &[Reach]) -> Got<Vec<(Reach, bool)>> {
        let refused = argv::probe_refused();
        let what = What::both(refused);
        // As the check asked it: a probe the host cannot say is there is
        // launched, and the launch says what is wrong.
        let there = self.ask(Op::Reach, &What::none(), &argv::probe_info(&self.project));
        if !there.is_ok_and(|o| o.ok()) {
            let line = argv::probe_launch(&self.project);
            let how = How::RunLastErrorWithin(PROBE_LAUNCH_BOUND.within);
            let out = self
                .answer(Op::Reach, &what, &line, None, how)
                .map_err(|f| named(f, PROBE_LAUNCH_BOUND))?;
            if !out.ok() {
                return Err(Fault::Refused(
                    Refusal::Invalid,
                    Said::about(what.exit.as_deref(), &out.failure()),
                ));
            }
        }
        let hosts: Vec<&str> = targets
            .iter()
            .filter_map(|r| match r {
                Reach::CodeHost(h) => Some(h.as_str()),
                Reach::Gateway(_) => None,
            })
            .collect();
        // First, since it waits for the network of a machine just started.
        // What it does not print was not reached, whatever ended it.
        let mut reached = String::new();
        if !hosts.is_empty() {
            let line = argv::probe_hosts(&self.project, &hosts);
            if let Ok(o) = self.ask(Op::Reach, &What::none(), &line) {
                reached = String::from_utf8_lossy(&o.stdout).into_owned();
            }
        }
        let answers = |r: &Reach| match r {
            Reach::CodeHost(h) => reached.lines().any(|l| l.trim() == h.as_str()),
            Reach::Gateway(at) => self
                .ask(
                    Op::Reach,
                    &What::none(),
                    &argv::probe_gateway(&self.project, *at),
                )
                .is_ok_and(|o| o.ok()),
        };
        Ok(targets.iter().map(|r| (r.clone(), answers(r))).collect())
    }
}
