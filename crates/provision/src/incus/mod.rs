//! The Incus adapter of the machine port: the one module that knows Incus.
//! `argv` writes its command lines, `classify` reads its answers, and
//! `transport` carries them. The bounds of today are kept here (R6): the
//! bound on a question for asks and inputs, and none yet for a launch, a
//! push or a step that streams, each counted by `incus-unbounded` until it
//! has one.

pub(crate) mod argv;
mod classify;
pub(crate) mod transport;

use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use crate::backend::Output;
use crate::create::{BOOT_PAUSE, Boot as BootSeen, Runner, TIMED_OUT, boot_state};
use crate::machines::{
    Boot, Bound, Bridge, BridgeProbe, BridgeSpec, Did, Ended, Fault, Force, Got, GuestFile,
    GuestPath, HostCommand, HostPath, Ids, Keep, MachineHost, MachineName, MachineSpec,
    MachineState, Machines, NameSuffix, Nic, Note, Op, Pool, Presence, Ran, Reach, Refusal, Run,
    Said, Secret, Sent, Size, Target, UserName, Version,
};
use argv::Line;
use transport::{How, OverRunner, Transport};

/// The machine port over Incus, on a transport.
pub struct IncusMachines<T: Transport> {
    t: T,
}

/// The port over today's runner: what a caller gets while it still holds a
/// `Runner` (IND-G1's expand).
pub fn over_runner<R: Runner + ?Sized>(r: &R) -> IncusMachines<OverRunner<'_, R>> {
    IncusMachines::new(OverRunner(r))
}

fn invalid(text: &str) -> Fault {
    Fault::Refused(Refusal::Invalid, Said::new(text))
}

fn unread(op: Op, why: &str) -> Fault {
    Fault::Unread {
        op,
        why: Said::new(why),
    }
}

/// How a run is carried, from what it keeps, its input and its bound: the
/// ways of running there are today. A streamed run has no bound yet.
fn how(run: &Run) -> Result<How, Fault> {
    let ask = |d: Duration, within: How, plain: How| {
        if d == crate::create::ASK_BOUND {
            plain
        } else {
            within
        }
    };
    match (run.stdin.is_some(), run.keep, run.within) {
        (true, Keep::FirstLine, Bound::Within(d)) => Ok(ask(d, How::InputWithin(d), How::Input)),
        (false, Keep::FirstLine, Bound::Within(d)) => Ok(ask(d, How::AskWithin(d), How::Ask)),
        (false, Keep::LastLine, Bound::Unbounded) => Ok(How::RunLastError),
        (false, Keep::Stream, Bound::Unbounded) => Ok(How::RunEnv),
        _ => Err(invalid(
            "a run that streams or keeps its last line takes no input and no bound yet",
        )),
    }
}

impl<T: Transport> IncusMachines<T> {
    pub fn new(t: T) -> IncusMachines<T> {
        IncusMachines { t }
    }

    /// The transport, for a test that reads what it was asked.
    pub fn transport(&self) -> &T {
        &self.t
    }

    /// `line`'s answer, whatever its status.
    fn answer(&self, op: Op, line: &Line, stdin: Option<&Secret>, how: How) -> Got<Output> {
        self.t
            .call(line, stdin.map(Secret::bytes), how)
            .map_err(|e| classify::io(op, &e, how.bound()))
    }

    fn ask(&self, op: Op, line: &Line) -> Got<Output> {
        self.answer(op, line, None, How::Ask)
    }

    /// `line`'s answer when it exited 0.
    fn must(&self, op: Op, line: &Line, stdin: Option<&Secret>, how: How) -> Got<Output> {
        let out = self.answer(op, line, stdin, how)?;
        if out.ok() {
            Ok(out)
        } else {
            Err(classify::failed(&out))
        }
    }

    fn done(&self, op: Op, line: &Line, how: How) -> Did {
        self.must(op, line, None, how).map(|_| ())
    }

    /// A run in a machine: a guest that exits non-zero is an answer, Incus
    /// refusing the exec is not.
    fn ran(&self, op: Op, line: &Line, run: &Run) -> Got<Ran> {
        let how = how(run)?;
        let out = self.answer(op, line, run.stdin.as_ref(), how)?;
        if let Some(fault) = classify::exec_refused(&out) {
            return Err(fault);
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

    /// A question asked in a machine as root, read only when it exited 0.
    fn root_ask(&self, op: Op, line: &Line) -> Got<Output> {
        let out = self.ask(op, line)?;
        if let Some(fault) = classify::exec_refused(&out) {
            return Err(fault);
        }
        Ok(out)
    }

    fn device(&self, n: &str, key: &str) -> Got<Option<String>> {
        let out = self.ask(Op::Nic, &argv::device_get(n, key))?;
        if out.ok() {
            return Ok(Some(classify::line(&out.stdout)));
        }
        match classify::failed(&out) {
            Fault::Refused(Refusal::Invalid, _) => Ok(None),
            fault => Err(fault),
        }
    }

    fn state_doc(&self, op: Op, n: &str) -> Got<Option<classify::State>> {
        let out = self.ask(op, &argv::state(n))?;
        if !out.ok() {
            return match classify::failed(&out) {
                Fault::NotFound(_) => Ok(None),
                fault => Err(fault),
            };
        }
        classify::parse_state(&out.stdout)
            .map(Some)
            .map_err(|e| unread(op, &e))
    }
}

impl<T: Transport> MachineState for IncusMachines<T> {
    fn state(&self, t: &Target) -> Got<Presence> {
        match self.state_doc(Op::State, t.name())? {
            None => Ok(Presence::Missing),
            Some(doc) => doc.presence().map_err(|e| unread(Op::State, &e)),
        }
    }
}

impl<T: Transport> Machines for IncusMachines<T> {
    fn launch(&self, t: &Target, spec: &MachineSpec) -> Did {
        let n = t.name();
        // As today's step: asked first, and launched only when not there.
        if self.ask(Op::Launch, &argv::info(n))?.ok() {
            return Err(Fault::Refused(
                Refusal::Exists,
                Said::new(&format!("{n} is there already")),
            ));
        }
        self.done(Op::Launch, &argv::launch(n, spec), How::RunEnv)
    }

    fn start(&self, t: &Target) -> Did {
        let out = self.ask(Op::Start, &argv::start(t.name()))?;
        if out.ok() || classify::already(&out) {
            return Ok(());
        }
        Err(classify::failed(&out))
    }

    fn stop(&self, t: &Target) -> Did {
        let out = self.ask(Op::Stop, &argv::stop(t.name()))?;
        if out.ok() || classify::already(&out) {
            return Ok(());
        }
        Err(classify::failed(&out))
    }

    fn delete(&self, t: &Target, force: Force) -> Did {
        self.done(Op::Delete, &argv::delete(t.name(), force), How::Ask)
    }

    fn wait_booted(&self, t: &Target, limit: Duration) -> Got<Boot> {
        let n = t.name();
        let line = argv::boot(n);
        let mut spent = Duration::ZERO;
        loop {
            let began = Instant::now();
            // An ask that could not be answered at all ends the wait: asking
            // again would wait as long.
            let out = self.t.call(&line, None, How::Ask).map_err(|e| {
                match classify::io(Op::WaitBooted, &e, How::Ask.bound()) {
                    Fault::NoAnswer {
                        op, bound, sent, ..
                    } => Fault::NoAnswer {
                        op,
                        bound,
                        sent,
                        said: Said::new(&format!("{n}: {e}")),
                    },
                    _ => Fault::Unreachable(Said::new(&format!("{n}: {e}"))),
                }
            })?;
            let seen = match boot_state(&out) {
                BootSeen::Done => return Ok(Boot::Running),
                BootSeen::Degraded => return Ok(Boot::Degraded),
                BootSeen::Waiting(state) => state,
            };
            spent += began.elapsed() + BOOT_PAUSE;
            if spent >= limit {
                return Err(Fault::NoAnswer {
                    op: Op::WaitBooted,
                    bound: limit,
                    sent: Sent::No,
                    said: Said::new(&format!(
                        "container {n} has not booted after {} seconds, last state: {seen}; \
                         `{} exec {n} -- systemctl list-jobs` shows what it waits for",
                        limit.as_secs(),
                        argv::PROGRAM,
                    )),
                });
            }
            self.t.pause(BOOT_PAUSE);
        }
    }

    fn size(&self, t: &Target) -> Got<Size> {
        let n = t.name();
        let read = |key: &str| -> Got<String> {
            let out = self.must(Op::Size, &argv::config_get(n, key), None, How::Ask)?;
            Ok(classify::line(&out.stdout))
        };
        let cpu = read(argv::CPU_KEY)?;
        let memory = read(argv::MEMORY_KEY)?;
        let cpus: u16 = cpu
            .parse()
            .map_err(|_| unread(Op::Size, &format!("{} is {cpu:?}", argv::CPU_KEY)))?;
        let mib = classify::memory_mib(&memory)
            .ok_or_else(|| unread(Op::Size, &format!("{} is {memory:?}", argv::MEMORY_KEY)))?;
        Size::new(cpus, mib).map_err(|e| unread(Op::Size, &e.to_string()))
    }

    fn resize(&self, t: &Target, to: Size) -> Did {
        self.done(Op::Resize, &argv::resize(t.name(), to), How::RunEnv)
    }

    fn nic(&self, t: &Target) -> Got<Option<Nic>> {
        let n = t.name();
        let Some(isolated) = self.device(n, argv::ISOLATION_KEY)? else {
            return Ok(None);
        };
        let ipv4 = match self.device(n, argv::ADDRESS_KEY)?.filter(|a| !a.is_empty()) {
            None => None,
            Some(a) => Some(
                a.parse::<Ipv4Addr>()
                    .map_err(|_| unread(Op::Nic, &format!("{} is {a:?}", argv::ADDRESS_KEY)))?,
            ),
        };
        let filtered = self.device(n, argv::FILTERING_KEY)?;
        Ok(Some(Nic {
            port_isolated: isolated == "true",
            ipv4,
            ipv4_filtered: filtered.as_deref() == Some("true"),
        }))
    }

    fn set_nic(&self, t: &Target, nic: &Nic) -> Did {
        let n = t.name();
        // A machine made before isolation, or by hand, has its profile's
        // device until it is overridden, and only its own can be set.
        if !self
            .ask(Op::SetNic, &argv::device_get(n, argv::ISOLATION_KEY))?
            .ok()
        {
            self.done(Op::SetNic, &argv::device_override(n, nic), How::RunEnv)?;
        }
        self.done(Op::SetNic, &argv::device_set(n, nic), How::RunEnv)
    }

    fn note(&self, m: &MachineName, n: Note) -> Got<Option<String>> {
        let out = self.must(Op::Note, &argv::note_get(m.as_str(), n), None, How::Ask)?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Ok((!text.is_empty()).then_some(text))
    }

    fn set_note(&self, m: &MachineName, n: Note, text: &str) -> Did {
        if text.contains(['\n', '\0']) {
            return Err(invalid("a note is one line"));
        }
        self.done(Op::SetNote, &argv::note_set(m.as_str(), n, text), How::Ask)
    }

    fn clear_note(&self, m: &MachineName, n: Note) -> Did {
        self.done(Op::ClearNote, &argv::note_unset(m.as_str(), n), How::Ask)
    }

    fn exec(&self, t: &Target, run: &Run) -> Got<Ran> {
        self.ran(Op::Exec, &argv::exec(t.name(), run), run)
    }

    fn run_fed(&self, feed: &HostCommand, t: &Target, run: &Run) -> Got<Ran> {
        if run.stdin.is_some() {
            return Err(invalid("a fed run takes its input from its feed"));
        }
        self.ran(Op::RunFed, &argv::run_fed(feed, t.name(), run), run)
    }

    fn push(&self, t: &Target, from: &HostPath, to: &GuestFile, tree: bool) -> Did {
        let line = argv::push(t.name(), from, to, tree)
            .ok_or_else(|| invalid("a push names its owner by numeric ids"))?;
        self.done(Op::Push, &line, How::RunEnv)
    }

    fn put(&self, t: &Target, to: &GuestFile, body: &Secret) -> Did {
        let line = argv::put(t.name(), to).ok_or_else(|| invalid("a put needs a mode"))?;
        let out = self.answer(Op::Put, &line, Some(body), How::Input)?;
        if out.ok() {
            Ok(())
        } else {
            Err(classify::failed(&out))
        }
    }

    fn install_program(&self, t: &Target, from: &HostPath, name: &str) -> Did {
        let plain =
            !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\0', ' ', '\n']);
        if !plain {
            return Err(invalid("a program's name is one plain word"));
        }
        let n = t.name();
        self.done(
            Op::InstallProgram,
            &argv::install_push(n, from, name),
            How::RunEnv,
        )?;
        self.done(
            Op::InstallProgram,
            &argv::install_move(n, name),
            How::RunEnv,
        )
    }

    fn read(&self, t: &Target, p: &GuestPath) -> Got<Option<Vec<u8>>> {
        let out = self.root_ask(Op::Read, &argv::cat(t.name(), p))?;
        if out.ok() {
            Ok(Some(out.stdout))
        } else if classify::missing_file(&out) {
            Ok(None)
        } else {
            Err(classify::failed(&out))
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
        let line = argv::pull(t.name(), from, to, tree, within);
        let out = self.answer(Op::Pull, &line, None, How::RunEnv)?;
        match out.status {
            Some(0) => Ok(()),
            Some(c) if TIMED_OUT.contains(&c) => Err(Fault::NoAnswer {
                op: Op::Pull,
                bound: within,
                sent: Sent::Maybe,
                said: Said::new(&out.failure()),
            }),
            _ => Err(classify::failed(&out)),
        }
    }

    fn ids(&self, t: &Target, user: &UserName) -> Got<Ids> {
        let n = t.name();
        let u = user.as_str();
        let read = |flag: &str| -> Got<u32> {
            let out = self.root_ask(Op::Ids, &argv::id(n, flag, u))?;
            if !out.ok() {
                return Err(Fault::Refused(
                    Refusal::Invalid,
                    Said::new(&format!("id {flag} {u}: {}", out.failure())),
                ));
            }
            classify::number(&out.stdout)
                .ok_or_else(|| unread(Op::Ids, &format!("id {flag} {u}: not a number")))
        };
        Ok(Ids {
            uid: read("-u")?,
            gid: read("-g")?,
        })
    }

    fn root_disk_used(&self, m: &MachineName) -> Got<u64> {
        let doc = self
            .state_doc(Op::RootDiskUsed, m.as_str())?
            .ok_or_else(|| Fault::NotFound(Said::new(&format!("{} not found", m.as_str()))))?;
        doc.root_usage()
            .ok_or_else(|| unread(Op::RootDiskUsed, "the state names no root disk usage"))
    }
}

impl<T: Transport> MachineHost for IncusMachines<T> {
    fn version(&self) -> Got<Option<Version>> {
        // Not installed, or not answering, is no version: the preflight
        // says what to install.
        match self.ask(Op::Version, &argv::version()) {
            Ok(out) if out.ok() => Ok(classify::version(&String::from_utf8_lossy(&out.stdout))),
            Ok(_) | Err(Fault::Unreachable(_)) => Ok(None),
            Err(fault) => Err(fault),
        }
    }

    fn pool(&self) -> Got<Option<Pool>> {
        let out = self.ask(Op::Pool, &argv::pool_show())?;
        Ok(out.ok().then(|| Pool {
            name: "default".to_owned(),
        }))
    }

    fn init_storage(&self) -> Did {
        let preseed = Secret::new(argv::PRESEED);
        self.must(
            Op::InitStorage,
            &argv::init_storage(),
            Some(&preseed),
            How::Input,
        )
        .map(|_| ())
    }

    fn bridge(&self) -> Got<Option<Bridge>> {
        if !self.ask(Op::Bridge, &argv::bridge_show())?.ok() {
            return Ok(None);
        }
        let get = |key: &str| -> Got<String> {
            let out = self.must(Op::Bridge, &argv::bridge_get(key), None, How::Ask)?;
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
        };
        let at = get(argv::ADDRESS_KEY)?;
        let (ip, prefix) = classify::address(&at)
            .ok_or_else(|| unread(Op::Bridge, &format!("{} is {at:?}", argv::ADDRESS_KEY)))?;
        Ok(Some(Bridge {
            at: ip,
            prefix,
            names: get(argv::DNSMASQ_KEY)?,
        }))
    }

    fn create_bridge(&self, spec: &BridgeSpec) -> Did {
        self.done(Op::CreateBridge, &argv::bridge_create(spec), How::Ask)
    }

    fn set_bridge_names(&self, suffix: &NameSuffix, at: Ipv4Addr) -> Did {
        self.done(
            Op::SetBridgeNames,
            &argv::bridge_names(suffix, at),
            How::Ask,
        )
    }

    fn profile_on_bridge(&self) -> Got<bool> {
        Ok(self.ask(Op::ProfileOnBridge, &argv::profile_get())?.ok())
    }

    fn attach_profile(&self) -> Did {
        self.done(Op::AttachProfile, &argv::profile_add(), How::Ask)
    }
}

impl<T: Transport> BridgeProbe for IncusMachines<T> {
    fn reach(&self, targets: &[Reach]) -> Got<Vec<(Reach, bool)>> {
        let probed = self.probe(targets);
        // Removed whatever the probe found, as today.
        let _ = self.ask(Op::Reach, &argv::probe_delete());
        probed
    }
}

impl<T: Transport> IncusMachines<T> {
    fn probe(&self, targets: &[Reach]) -> Got<Vec<(Reach, bool)>> {
        if !self.ask(Op::Reach, &argv::probe_info())?.ok() {
            let refused = argv::probe_refused();
            let out = self
                .answer(Op::Reach, &argv::probe_launch(), None, How::RunLastError)
                .map_err(|f| invalid(&format!("{refused}: {f}")))?;
            if !out.ok() {
                return Err(invalid(&format!("{refused}: {}", out.failure())));
            }
        }
        targets
            .iter()
            .map(|r| {
                let ok = self
                    .ask(Op::Reach, &argv::probe_reach(*r))
                    .is_ok_and(|o| o.ok());
                Ok((*r, ok))
            })
            .collect()
    }
}
