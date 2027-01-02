//! A world of machines in memory, behind the `fakes` feature: what the port
//! promises, kept by a map instead of a host. Every call is kept as a typed
//! [`Call`]; a body put in a machine is kept as its length, and the bodies
//! apart, so a test can show a secret reached no record.

use std::collections::{BTreeMap, VecDeque};
use std::net::Ipv4Addr;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use super::{
    ASK_BOUND, Boot, Bound, Bridge, BridgeProbe, BridgeSpec, Did, Ended, Fault, Force, Got,
    GuestCommand, GuestFile, GuestPath, HostCommand, HostPath, Ids, Kind, Lease, Limits,
    MachineHost, MachineName, MachineSpec, MachineState, Machines, NameSuffix, Nic, Note, Op,
    OwnNic, Pool, Presence, ProgramName, PutFile, Ran, Reach, Refusal, RootDisk, RootUsage, Run,
    Said, Secret, Sent, Service, Size, Status, Target, UserName, Version, Who,
};
use super::{
    DELETE_BOUND, LAUNCH_BOUND, NIC_BOUND, PROBE_LAUNCH_BOUND, PROGRAM_PUSH_BOUND, PUSH_BOUND,
    RESIZE_BOUND, SHOW_BOUND, WriteBound, put_bound,
};
use crate::cycles;

/// One call the fake was asked, with what a test may assert on. A secret
/// is kept as its length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    State(Target),
    Exists(Target),
    Launch(Target, MachineSpec),
    Start(Target),
    Stop(Target),
    Delete(Target, Force),
    WaitBooted(Target, Duration),
    Limits(Target),
    Resize(Target, Size),
    Nic(Target),
    SetNic(Target, Nic),
    StopHard(Target),
    Unplug(Target),
    PlugIn(Target),
    Show(Target, HostPath, GuestPath),
    Shown(Target),
    Leases,
    Annexes,
    Note(MachineName, Note),
    SetNote(MachineName, Note, String),
    ClearNote(MachineName, Note),
    /// The run, its standard input taken out, and that input's length.
    Exec(Target, Run, Option<usize>),
    RunFed(HostCommand, Target, Run, Option<usize>),
    Push(Target, HostPath, GuestFile, bool),
    Put(Target, PutFile, usize),
    InstallProgram(Target, HostPath, ProgramName),
    Read(Target, GuestPath),
    Remove(Target, GuestPath),
    RemoveFile(Target, GuestPath),
    Pull(Target, GuestPath, HostPath, bool, Duration),
    Ids(Target, UserName),
    RootDiskUsed(MachineName),
    Version,
    Project,
    Pool,
    PoolSource(String),
    InitStorage,
    Bridge,
    BridgeNames(Ipv4Addr),
    CreateBridge(BridgeSpec),
    SetBridgeNames(NameSuffix, Ipv4Addr),
    ProfileOnBridge,
    AttachProfile,
    Reach(Vec<Reach>),
}

impl Call {
    pub fn op(&self) -> Op {
        match self {
            Call::State(_) | Call::Exists(_) | Call::Annexes => Op::State,
            Call::Launch(..) => Op::Launch,
            Call::Start(_) => Op::Start,
            Call::Stop(_) | Call::StopHard(_) => Op::Stop,
            Call::Delete(..) => Op::Delete,
            Call::WaitBooted(..) => Op::WaitBooted,
            Call::Limits(_) => Op::Size,
            Call::Resize(..) => Op::Resize,
            Call::Nic(_) => Op::Nic,
            Call::SetNic(..) | Call::Unplug(_) | Call::PlugIn(_) => Op::SetNic,
            Call::Show(..) => Op::Show,
            Call::Shown(_) => Op::Shown,
            Call::Leases => Op::Leases,
            Call::Note(..) => Op::Note,
            Call::SetNote(..) => Op::SetNote,
            Call::ClearNote(..) => Op::ClearNote,
            Call::Exec(..) => Op::Exec,
            Call::RunFed(..) => Op::RunFed,
            Call::Push(..) => Op::Push,
            Call::Put(..) => Op::Put,
            Call::InstallProgram(..) => Op::InstallProgram,
            Call::Read(..) => Op::Read,
            Call::Remove(..) | Call::RemoveFile(..) => Op::Remove,
            Call::Pull(..) => Op::Pull,
            Call::Ids(..) => Op::Ids,
            Call::RootDiskUsed(_) => Op::RootDiskUsed,
            Call::Version => Op::Version,
            Call::Project => Op::Project,
            Call::Pool => Op::Pool,
            Call::PoolSource(_) => Op::PoolSource,
            Call::InitStorage => Op::InitStorage,
            Call::Bridge => Op::Bridge,
            Call::BridgeNames(_) => Op::BridgeNames,
            Call::CreateBridge(_) => Op::CreateBridge,
            Call::SetBridgeNames(..) => Op::SetBridgeNames,
            Call::ProfileOnBridge => Op::ProfileOnBridge,
            Call::AttachProfile => Op::AttachProfile,
            Call::Reach(_) => Op::Reach,
        }
    }

    /// The call changes nothing. A guest command may change its machine,
    /// so an exec is never a read.
    pub fn is_read(&self) -> bool {
        !self.op().writes()
    }
}

/// How often a failure is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Times {
    Always,
    Once,
    /// After `n` calls of the operation that worked, on every call.
    After(usize),
    /// The call after `n` that worked, alone.
    Nth(usize),
}

/// How a call that was carried out loses its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LostAs {
    /// No answer within its bound.
    NoAnswer,
    /// The answer broke on its way back.
    Lost,
}

/// What a boot shows, one question at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootStep {
    Waiting,
    Degraded,
    Running,
}

/// No answer within `op`'s bound, in the words the Incus adapter says it
/// with: for a write, it may have happened.
pub fn times_out(op: Op) -> Fault {
    match write_bound(op) {
        Some(b) => bounded_no_answer(op, b),
        None => no_answer(op, ASK_BOUND),
    }
}

/// No answer to `op` within `b`, which it names.
fn bounded_no_answer(op: Op, b: WriteBound) -> Fault {
    let mut f = no_answer(op, b.within);
    if let Fault::NoAnswer { said, .. } = &mut f {
        *said = Said::new(&b.named(said.text()));
    }
    f
}

/// The bound of its own the Incus adapter names when `op` gets no answer:
/// a launch, a resize, a delete, a change of the network device and a push name
/// theirs, a program's install its push's, the first of its two, and the
/// bridge probe (`Op::Reach`) its launch's, the one call of a probe whose
/// lack of an answer it says; for the probe the adapter puts its own words
/// in front, which the fake leaves out. Any other call names the bound on
/// a question, but a pull, which names the bound its caller gives or that
/// bound plus `GUEST_KILL_AFTER` and `GUEST_MARGIN`. A launch and a network
/// device change first ask a question within the bound on a question, and
/// the fake never names that question's bound for them. A run names its
/// own bound instead (`at_its_bound`).
fn write_bound(op: Op) -> Option<WriteBound> {
    match op {
        Op::Launch => Some(LAUNCH_BOUND),
        Op::Resize => Some(RESIZE_BOUND),
        Op::Delete => Some(DELETE_BOUND),
        Op::SetNic => Some(NIC_BOUND),
        Op::Show => Some(SHOW_BOUND),
        Op::Push => Some(PUSH_BOUND),
        Op::InstallProgram => Some(PROGRAM_PUSH_BOUND),
        Op::Reach => Some(PROBE_LAUNCH_BOUND),
        _ => None,
    }
}

fn no_answer(op: Op, bound: Duration) -> Fault {
    Fault::NoAnswer {
        op,
        bound,
        sent: if op.writes() { Sent::Maybe } else { Sent::No },
        said: Said::new(&format!("incus: no answer in {bound:?}")),
    }
}

/// A run's lack of an answer names the run's own bound, as the adapter's
/// does.
fn at_its_bound(f: Fault, run: &Run) -> Fault {
    match (f, run.within) {
        (Fault::NoAnswer { op, .. }, Bound::Within(d)) => no_answer(op, d),
        (f, _) => f,
    }
}

/// A put that gets no answer names its own bound, when it has one, as the
/// adapter's does.
fn put_at_its_bound(f: Fault, t: &Target, to: &PutFile) -> Fault {
    match (f, put_bound(t, &to.owner)) {
        (Fault::NoAnswer { op, .. }, Some(b)) => bounded_no_answer(op, b),
        (f, _) => f,
    }
}

pub fn refuses(refusal: Refusal) -> Fault {
    Fault::Refused(refusal, Said::new("refused"))
}

/// An answer that does not read, such as an unknown state.
pub fn odd(op: Op, text: &str) -> Fault {
    Fault::Unread {
        op,
        why: Said::new(&format!("{text:?} does not read")),
    }
}

#[derive(Clone, Debug)]
struct Machine {
    presence: Presence,
    /// A status the port does not name, which the state does not read as.
    other: Option<String>,
    limits: Limits,
    nic: Option<Nic>,
    /// Its card is taken out: a device that is none.
    unplugged: bool,
    /// The host's folder it is shown, and where.
    shown: Option<(HostPath, GuestPath)>,
    notes: BTreeMap<Note, String>,
    users: BTreeMap<UserName, Ids>,
    files: Files,
    disk_used: RootUsage,
    boots: VecDeque<BootStep>,
}

struct Failing {
    op: Option<Op>,
    times: Times,
    seen: usize,
    fault: Fault,
    /// The call is carried out, and only its answer fails.
    applied: bool,
}

/// A machine's files by path, as pushes, puts and a test's guest commands
/// leave them.
pub type Files = BTreeMap<GuestPath, Vec<u8>>;

/// How a test's machine answers a run no answer was given for: from the
/// run, what it was given on its standard input and the machine's files,
/// which it may change. None leaves the run to the next, or to exit 0.
type Guest = Box<dyn Fn(&Target, &Run, &[u8], &mut Files) -> Option<Ran> + Send>;

/// What a copy down puts at its target on the host.
type Lay = Box<dyn Fn(&std::path::Path) + Send>;

#[derive(Default)]
struct World {
    machines: BTreeMap<Target, Machine>,
    /// What exists() answers for a target, over what its presence says.
    exists: BTreeMap<Target, Got<bool>>,
    answers: BTreeMap<(Target, Who, GuestCommand), VecDeque<Ran>>,
    guests: Vec<Guest>,
    /// What a copy down of a path lays on the host, where a test says.
    lays: BTreeMap<GuestPath, Lay>,
    /// The users a machine launched at a target has: the ones its first
    /// steps make, for a test that launches it.
    launch_users: BTreeMap<Target, BTreeMap<UserName, Ids>>,
    version: Option<Version>,
    /// The project the client has selected; None when the host cannot show
    /// it.
    project: Option<String>,
    pool: bool,
    /// Where each pool keeps its data, by its name.
    pool_sources: BTreeMap<String, String>,
    bridge: Option<Bridge>,
    /// The suffix the bridge's rules answer for, and the address they give.
    names: Option<(NameSuffix, Ipv4Addr)>,
    profile: bool,
    reachable: Vec<Reach>,
    failing: Vec<Failing>,
    /// The addresses that the bridge gave out, beside those of the devices.
    leases: Vec<Lease>,
}

/// The fake world.
#[derive(Default)]
pub struct FakeMachines {
    world: Mutex<World>,
    calls: Mutex<Vec<Call>>,
    bodies: Mutex<Vec<(Target, GuestPath, Vec<u8>)>>,
    pushed: Mutex<Vec<(Target, GuestPath, Vec<u8>)>>,
    lost: Mutex<Option<Fault>>,
}

fn said(t: &Target, what: &str) -> Said {
    Said::new(&format!("{}: {what}", t.name()))
}

impl FakeMachines {
    pub fn new() -> FakeMachines {
        FakeMachines::default()
    }

    fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A machine at `presence`, of size 1 CPU and 1 GiB with no device of
    /// its own. `Missing` takes it away.
    pub fn machine(&self, t: &Target, presence: Presence) -> &Self {
        let mut w = self.world();
        w.exists.remove(t);
        if presence == Presence::Missing {
            w.machines.remove(t);
            return self;
        }
        let size = Size::new(1, 1024).expect("a size of 1 is valid");
        w.machines
            .entry(t.clone())
            .or_insert_with(|| Machine {
                presence,
                other: None,
                limits: Limits::of(size),
                nic: None,
                unplugged: false,
                shown: None,
                notes: BTreeMap::new(),
                users: BTreeMap::new(),
                files: BTreeMap::new(),
                disk_used: RootUsage::NotKnown,
                boots: VecDeque::new(),
            })
            .presence = presence;
        self
    }

    /// What exists() answers for `t`, over what its presence says: there
    /// while its own state says it is gone, gone while its state reads
    /// there, or a read that cannot answer.
    pub fn exists_as(&self, t: &Target, got: Got<bool>) -> &Self {
        self.world().exists.insert(t.clone(), got);
        self
    }

    fn with_machine(&self, t: &Target, f: impl FnOnce(&mut Machine)) -> &Self {
        if let Some(m) = self.world().machines.get_mut(t) {
            f(m);
        }
        self
    }

    /// A machine there in a status the port does not name, `Frozen` say.
    pub fn in_status(&self, t: &Target, word: &str) -> &Self {
        self.machine(t, Presence::Stopped);
        self.with_machine(t, |m| m.other = Some(word.to_owned()))
    }

    /// The machine's network device: its own with `nic`'s settings, or
    /// none while it is its profile's.
    pub fn with_nic(&self, t: &Target, nic: Option<Nic>) -> &Self {
        self.with_machine(t, |m| m.nic = nic)
    }

    /// The bridge gave `at` to the machine `name`, whose device names none.
    pub fn leased(&self, name: &str, at: Ipv4Addr) -> &Self {
        self.world().leases.push(Lease {
            machine: name.to_owned(),
            at,
        });
        self
    }

    /// The host's folder that the machine is shown, and where.
    pub fn with_shown(&self, t: &Target, from: HostPath, at: GuestPath) -> &Self {
        self.with_machine(t, |m| m.shown = Some((from, at)))
    }

    pub fn sized(&self, t: &Target, size: Size) -> &Self {
        self.with_machine(t, |m| m.limits = Limits::of(size))
    }

    /// Limits as a host may have them that no size gives: none, pinned or
    /// a share.
    pub fn limited(&self, t: &Target, limits: Limits) -> &Self {
        self.with_machine(t, |m| m.limits = limits)
    }

    pub fn user(&self, t: &Target, name: &UserName, ids: Ids) -> &Self {
        self.with_machine(t, |m| {
            m.users.insert(name.clone(), ids);
        })
    }

    /// A machine launched at `t` has the user `name`, as the steps after
    /// its launch make it.
    pub fn launches_with(&self, t: &Target, name: &UserName, ids: Ids) -> &Self {
        self.world()
            .launch_users
            .entry(t.clone())
            .or_default()
            .insert(name.clone(), ids);
        self
    }

    pub fn file(&self, t: &Target, path: &GuestPath, bytes: &[u8]) -> &Self {
        self.with_machine(t, |m| {
            m.files.insert(path.clone(), bytes.to_vec());
        })
    }

    pub fn disk_used(&self, t: &Target, used: RootUsage) -> &Self {
        self.with_machine(t, |m| m.disk_used = used)
    }

    /// What a machine's boot shows, in turn. A boot that shows only
    /// `Waiting` does not end within any limit.
    pub fn boots(&self, t: &Target, steps: &[BootStep]) -> &Self {
        self.with_machine(t, |m| m.boots = steps.iter().copied().collect())
    }

    /// The answers `cmd` as `who` gives in `t`, in turn, the last again.
    pub fn answer(&self, t: &Target, who: &Who, cmd: &GuestCommand, answers: &[Ran]) -> &Self {
        self.world().answers.insert(
            (t.clone(), who.clone(), cmd.clone()),
            answers.iter().cloned().collect(),
        );
        self
    }

    /// Runs with no answer of their own are answered by `guest`, the last
    /// given first.
    pub fn guest(
        &self,
        guest: impl Fn(&Target, &Run, &[u8], &mut Files) -> Option<Ran> + Send + 'static,
    ) -> &Self {
        self.world().guests.push(Box::new(guest));
        self
    }

    /// A copy down of `path` is laid on the host by `lay`, which is given the
    /// target. Without one, a file comes down as its bytes and a folder as an
    /// empty one.
    pub fn lays(&self, path: &GuestPath, lay: impl Fn(&std::path::Path) + Send + 'static) -> &Self {
        self.world().lays.insert(path.clone(), Box::new(lay));
        self
    }

    /// A machine's files now, without a call being kept.
    pub fn files(&self, t: &Target) -> Files {
        self.world()
            .machines
            .get(t)
            .map(|m| m.files.clone())
            .unwrap_or_default()
    }

    pub fn host(&self, version: Option<Version>, pool: bool, profile: bool) -> &Self {
        let mut w = self.world();
        w.version = version;
        w.pool = pool;
        w.profile = profile;
        self
    }

    /// The project the client has selected; None when the host cannot show
    /// it.
    pub fn with_project(&self, name: Option<&str>) -> &Self {
        self.world().project = name.map(str::to_owned);
        self
    }

    /// Where the pool `name` keeps its data on the host.
    pub fn pool_source(&self, name: &str, source: &str) -> &Self {
        self.world()
            .pool_sources
            .insert(name.to_owned(), source.to_owned());
        self
    }

    pub fn with_bridge(&self, bridge: Option<Bridge>) -> &Self {
        self.world().bridge = bridge;
        self
    }

    /// The bridge's rules answer `suffix` with `at`.
    pub fn with_bridge_names(&self, suffix: &NameSuffix, at: Ipv4Addr) -> &Self {
        self.world().names = Some((suffix.clone(), at));
        self
    }

    /// What a machine on the bridge reaches.
    pub fn reachable(&self, targets: &[Reach]) -> &Self {
        self.world().reachable = targets.to_vec();
        self
    }

    /// Calls of `op` fail with `fault`, `times` over.
    pub fn fail(&self, op: Op, times: Times, fault: Fault) -> &Self {
        self.world().failing.push(Failing {
            op: Some(op),
            times,
            seen: 0,
            fault,
            applied: false,
        });
        self
    }

    /// Calls of `op` are carried out, then their answer is lost as `how`
    /// says, with `sent: Maybe` for a write and `No` for a read, as the
    /// adapter says it.
    pub fn lose_answer(&self, op: Op, times: Times, how: LostAs) -> &Self {
        let sent = if op.writes() { Sent::Maybe } else { Sent::No };
        let fault = match how {
            LostAs::NoAnswer => times_out(op),
            LostAs::Lost => Fault::Lost {
                op,
                sent,
                said: Said::new("the answer was lost"),
            },
        };
        self.world().failing.push(Failing {
            op: Some(op),
            times,
            seen: 0,
            fault,
            applied: true,
        });
        self
    }

    /// Every call fails as if the host's tools could not be reached.
    pub fn unreachable(&self) -> &Self {
        self.world().failing.push(Failing {
            op: None,
            times: Times::Always,
            seen: 0,
            fault: Fault::Unreachable(Said::new("cannot reach the machine host")),
            applied: false,
        });
        self
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// No call matched `p`.
    pub fn never(&self, p: impl Fn(&Call) -> bool) -> bool {
        !self.calls().iter().any(p)
    }

    /// The bodies put in machines, apart from the calls.
    pub fn bodies(&self) -> Vec<(Target, GuestPath, Vec<u8>)> {
        self.bodies
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// What each push of a file carried, in turn, read as it was pushed.
    pub fn pushed(&self) -> Vec<(Target, GuestPath, Vec<u8>)> {
        self.pushed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// A machine's presence now, without a call being kept.
    pub fn presence(&self, t: &Target) -> Presence {
        self.world()
            .machines
            .get(t)
            .map_or(Presence::Missing, |m| m.presence)
    }

    /// Keep `call`, then give the failure armed for its operation, if any.
    fn call(&self, call: Call) -> Did {
        let op = call.op();
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(call);
        let mut w = self.world();
        let mut hit = None;
        for (i, f) in w.failing.iter_mut().enumerate() {
            if f.op.is_some_and(|o| o != op) {
                continue;
            }
            let fails = match f.times {
                Times::Always | Times::Once => true,
                Times::After(n) => f.seen >= n,
                Times::Nth(n) => f.seen == n,
            };
            f.seen += 1;
            if fails {
                let once = matches!(f.times, Times::Once | Times::Nth(_));
                hit = Some((i, f.fault.clone(), once, f.applied));
                break;
            }
        }
        let Some((i, fault, once, applied)) = hit else {
            return Ok(());
        };
        if once {
            w.failing.remove(i);
        }
        // A read changes nothing, so losing its answer is failing it.
        if applied && op.writes() {
            drop(w);
            *self.lost.lock().unwrap_or_else(|e| e.into_inner()) = Some(fault);
            return Ok(());
        }
        Err(fault)
    }

    /// `write`'s answer, unless it is to be lost after it was carried out.
    fn apply<T>(&self, write: impl FnOnce() -> Got<T>) -> Got<T> {
        let r = write();
        let lost = self.lost.lock().unwrap_or_else(|e| e.into_inner()).take();
        match (r, lost) {
            (Ok(_), Some(fault)) => Err(fault),
            (r, _) => r,
        }
    }

    fn there<T>(&self, t: &Target, f: impl FnOnce(&mut Machine) -> Got<T>) -> Got<T> {
        match self.world().machines.get_mut(t) {
            Some(m) => f(m),
            None => Err(Fault::NotFound(said(t, "not found"))),
        }
    }

    fn running<T>(&self, t: &Target, f: impl FnOnce(&mut Machine) -> Got<T>) -> Got<T> {
        self.there(t, |m| {
            if m.presence != Presence::Running {
                return Err(Fault::NotRunning(said(t, "not running")));
            }
            f(m)
        })
    }

    fn note_of(&self, m: &MachineName) -> Target {
        Target::Factory(m.clone())
    }

    fn ran(&self, t: &Target, run: &Run, input: Option<&[u8]>) -> Got<Ran> {
        self.running(t, |_| Ok(()))?;
        let mut w = self.world();
        let key = (t.clone(), run.who.clone(), run.cmd.clone());
        let ran = match w.answers.get_mut(&key) {
            Some(q) if q.len() > 1 => q.pop_front(),
            Some(q) => q.front().cloned(),
            None => None,
        };
        let World {
            machines, guests, ..
        } = &mut *w;
        let ran = ran.or_else(|| {
            let files = &mut machines.get_mut(t)?.files;
            let own = run.stdin.as_ref().map(|s| s.expose().as_bytes());
            let stdin = input.or(own).unwrap_or_default();
            guests.iter().rev().find_map(|g| g(t, run, stdin, files))
        });
        // A machine runs no cycle unless a test says so.
        let looks = run.cmd.args().first().is_some_and(|at| at == cycles::TREE);
        let ran = ran.or_else(|| {
            looks.then(|| Ran {
                ended: Ended::Exit(0),
                stdout: format!("{}\n", cycles::FIRST).into_bytes(),
                said: String::new(),
            })
        });
        Ok(ran.unwrap_or(Ran {
            ended: Ended::Exit(0),
            stdout: Vec::new(),
            said: String::new(),
        }))
    }
}

fn without_stdin(run: &Run) -> (Run, Option<usize>) {
    let len = run.stdin.as_ref().map(|s| s.expose().len());
    let mut kept = run.clone();
    kept.stdin = None;
    (kept, len)
}

/// The files under `dir`, each with its path relative to `dir`. A folder
/// that cannot be read holds nothing the fake can see: the refusal of the
/// push itself is the port's user's to give, not the fake's.
fn tree_bodies(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let rel = base.join(entry.file_name());
        if path.is_dir() {
            tree_bodies(&path, &rel, out);
        } else if let Ok(body) = std::fs::read(&path)
            && let Some(rel) = rel.to_str()
        {
            out.push((rel.to_owned(), body));
        }
    }
}

impl MachineState for FakeMachines {
    fn state(&self, t: &Target) -> Got<Presence> {
        match self.status(t)? {
            Status::Missing => Ok(Presence::Missing),
            Status::Stopped => Ok(Presence::Stopped),
            Status::Running => Ok(Presence::Running),
            Status::Other(word) => Err(odd(Op::State, &word)),
        }
    }

    fn status(&self, t: &Target) -> Got<Status> {
        self.call(Call::State(t.clone()))?;
        let other = self.world().machines.get(t).and_then(|m| m.other.clone());
        Ok(match (other, self.presence(t)) {
            (Some(word), _) => Status::Other(word),
            (None, Presence::Missing) => Status::Missing,
            (None, Presence::Stopped) => Status::Stopped,
            (None, Presence::Running) => Status::Running,
        })
    }

    /// A call of its own, of the state's operation, so a failure armed for
    /// `Op::State` fails it. The world answers from the machine's presence,
    /// unless `exists_as` said what the host's list says.
    fn exists(&self, t: &Target) -> Got<bool> {
        self.call(Call::Exists(t.clone()))?;
        if let Some(got) = self.world().exists.get(t) {
            return got.clone();
        }
        Ok(self.presence(t) != Presence::Missing)
    }
}

impl Machines for FakeMachines {
    fn launch(&self, t: &Target, spec: &MachineSpec) -> Did {
        self.apply(|| -> Did {
            self.call(Call::Launch(t.clone(), spec.clone()))?;
            if self.presence(t) != Presence::Missing {
                return Err(Fault::Refused(Refusal::Exists, said(t, "exists")));
            }
            self.machine(t, Presence::Running);
            let users = self.world().launch_users.get(t).cloned();
            self.with_machine(t, |m| {
                m.limits = Limits::of(spec.size);
                m.nic = Some(spec.nic);
                m.users.extend(users.unwrap_or_default());
                if spec.kind == Kind::Annex {
                    m.notes.insert(Note::Annex, t.name().to_owned());
                }
            });
            Ok(())
        })
    }

    fn start(&self, t: &Target) -> Did {
        self.apply(|| -> Did {
            self.call(Call::Start(t.clone()))?;
            self.there(t, |m| {
                m.presence = Presence::Running;
                Ok(())
            })
        })
    }

    fn stop(&self, t: &Target) -> Did {
        self.apply(|| -> Did {
            self.call(Call::Stop(t.clone()))?;
            self.there(t, |m| {
                m.presence = Presence::Stopped;
                Ok(())
            })
        })
    }

    fn delete(&self, t: &Target, force: Force) -> Did {
        self.apply(|| -> Did {
            self.call(Call::Delete(t.clone(), force))?;
            self.there(t, |m| match (m.presence, force) {
                (Presence::Running, Force::No) => {
                    Err(Fault::Refused(Refusal::Running, said(t, "runs")))
                }
                _ => Ok(()),
            })?;
            self.world().machines.remove(t);
            Ok(())
        })
    }

    fn wait_booted(&self, t: &Target, limit: Duration, seen: &mut dyn FnMut(&str)) -> Got<Boot> {
        self.call(Call::WaitBooted(t.clone(), limit))?;
        self.running(t, |m| {
            if m.boots.is_empty() {
                return Ok(Boot::Running);
            }
            let mut told = false;
            while let Some(step) = m.boots.pop_front() {
                match step {
                    // Said once, as the adapter says a state once.
                    BootStep::Waiting if !told => {
                        told = true;
                        seen("waiting");
                    }
                    BootStep::Waiting => {}
                    BootStep::Degraded => return Ok(Boot::Degraded),
                    BootStep::Running => return Ok(Boot::Running),
                }
            }
            Err(Fault::NoAnswer {
                op: Op::WaitBooted,
                bound: limit,
                sent: Sent::No,
                said: said(t, "has not booted"),
            })
        })
    }

    fn limits(&self, t: &Target) -> Got<Limits> {
        self.call(Call::Limits(t.clone()))?;
        self.there(t, |m| Ok(m.limits.clone()))
    }

    fn resize(&self, t: &Target, to: Size) -> Did {
        self.apply(|| -> Did {
            self.call(Call::Resize(t.clone(), to))?;
            self.there(t, |m| {
                m.limits = Limits::of(to);
                Ok(())
            })
        })
    }

    fn nic(&self, t: &Target) -> Got<Option<Nic>> {
        self.call(Call::Nic(t.clone()))?;
        self.there(t, |m| Ok(m.nic))
    }

    fn set_nic(&self, t: &Target, nic: &Nic) -> Got<OwnNic> {
        self.apply(|| -> Got<OwnNic> {
            self.call(Call::SetNic(t.clone(), *nic))?;
            self.there(t, |m| {
                if m.unplugged {
                    let why = said(t, "has no card to set");
                    return Err(Fault::Refused(Refusal::Invalid, why));
                }
                let (was, had) = match m.nic {
                    Some(had) => (OwnNic::Had, had),
                    None => (OwnNic::Made, Nic::default()),
                };
                // As `device set` does: isolation is always written, an
                // address and the filter only when given.
                m.nic = Some(Nic {
                    port_isolated: nic.port_isolated,
                    ipv4: nic.ipv4.or(had.ipv4),
                    ipv4_filtered: nic.ipv4_filtered || had.ipv4_filtered,
                });
                Ok(was)
            })
        })
    }

    fn show(&self, t: &Target, from: &HostPath, at: &GuestPath) -> Did {
        self.apply(|| -> Did {
            self.call(Call::Show(t.clone(), from.clone(), at.clone()))?;
            self.there(t, |m| {
                m.shown = Some((from.clone(), at.clone()));
                Ok(())
            })
        })
    }

    fn shown(&self, t: &Target) -> Got<Option<(HostPath, GuestPath)>> {
        self.call(Call::Shown(t.clone()))?;
        self.there(t, |m| Ok(m.shown.clone()))
    }

    fn leases(&self) -> Got<Vec<Lease>> {
        self.call(Call::Leases)?;
        let world = self.world();
        let held = world.machines.iter().filter_map(|(t, m)| {
            Some(Lease {
                machine: t.name().to_owned(),
                at: m.nic?.ipv4?,
            })
        });
        Ok(held.chain(world.leases.iter().cloned()).collect())
    }

    fn stop_hard(&self, t: &Target) -> Did {
        self.apply(|| -> Did {
            self.call(Call::StopHard(t.clone()))?;
            self.there(t, |m| {
                m.presence = Presence::Stopped;
                Ok(())
            })
        })
    }

    fn unplug(&self, t: &Target) -> Got<bool> {
        self.apply(|| -> Got<bool> {
            self.call(Call::Unplug(t.clone()))?;
            self.there(t, |m| {
                m.nic = Some(Nic::default());
                Ok(!std::mem::replace(&mut m.unplugged, true))
            })
        })
    }

    fn plug_in(&self, t: &Target) -> Got<bool> {
        self.apply(|| -> Got<bool> {
            self.call(Call::PlugIn(t.clone()))?;
            self.there(t, |m| {
                let was = std::mem::take(&mut m.unplugged);
                if was {
                    m.nic = None;
                }
                Ok(was)
            })
        })
    }

    fn annexes(&self) -> Got<Vec<Service>> {
        self.call(Call::Annexes)?;
        let world = self.world();
        Ok(world
            .machines
            .iter()
            .filter(|(_, m)| m.presence != Presence::Missing)
            .filter_map(|(t, m)| Service::launched_for(t.name(), m.notes.get(&Note::Annex)?))
            .collect())
    }

    fn note(&self, m: &MachineName, n: Note) -> Got<Option<String>> {
        self.call(Call::Note(m.clone(), n))?;
        self.there(&self.note_of(m), |m| Ok(m.notes.get(&n).cloned()))
    }

    fn set_note(&self, m: &MachineName, n: Note, text: &str) -> Did {
        self.apply(|| -> Did {
            self.call(Call::SetNote(m.clone(), n, text.to_owned()))?;
            self.there(&self.note_of(m), |m| {
                m.notes.insert(n, text.to_owned());
                Ok(())
            })
        })
    }

    fn clear_note(&self, m: &MachineName, n: Note) -> Did {
        self.apply(|| -> Did {
            self.call(Call::ClearNote(m.clone(), n))?;
            self.there(&self.note_of(m), |m| {
                m.notes.remove(&n);
                Ok(())
            })
        })
    }

    fn exec(&self, t: &Target, run: &Run) -> Got<Ran> {
        self.apply(|| -> Got<Ran> {
            let (kept, len) = without_stdin(run);
            self.call(Call::Exec(t.clone(), kept, len))?;
            self.ran(t, run, None)
        })
        .map_err(|f| at_its_bound(f, run))
    }

    fn exec_with(&self, t: &Target, run: &Run, input: &[u8]) -> Got<Ran> {
        self.apply(|| -> Got<Ran> {
            self.call(Call::Exec(t.clone(), run.clone(), Some(input.len())))?;
            self.ran(t, run, Some(input))
        })
        .map_err(|f| at_its_bound(f, run))
    }

    fn run_fed(&self, feed: &HostCommand, t: &Target, run: &Run) -> Got<Ran> {
        self.apply(|| -> Got<Ran> {
            let (kept, len) = without_stdin(run);
            self.call(Call::RunFed(feed.clone(), t.clone(), kept, len))?;
            self.ran(t, run, None)
        })
        .map_err(|f| at_its_bound(f, run))
    }

    fn push(&self, t: &Target, from: &HostPath, to: &GuestFile, tree: bool) -> Did {
        self.apply(|| -> Did {
            self.call(Call::Push(t.clone(), from.clone(), to.clone(), tree))?;
            // What the host file held as it was pushed: a test may remove it after.
            let bytes = if tree {
                Vec::new()
            } else {
                std::fs::read(from.as_path()).unwrap_or_default()
            };
            self.there(t, |m| {
                m.files.insert(to.path.clone(), bytes.clone());
                Ok(())
            })?;
            let mut pushed = self.pushed.lock().unwrap_or_else(|e| e.into_inner());
            if tree {
                // Every member of the pushed folder, with the bytes it
                // carried as it went in, under where the folder lands: a
                // law can read what this very run pushed, the `install`
                // of a recursive release push among them, from the port
                // alone.
                let Some(name) = from.as_path().file_name().and_then(|n| n.to_str()) else {
                    return Ok(());
                };
                let prefix = format!("{}/{}", to.path.as_str().trim_end_matches('/'), name);
                let mut bodies = Vec::new();
                tree_bodies(from.as_path(), std::path::Path::new(""), &mut bodies);
                for (rel, body) in bodies {
                    if let Ok(path) = GuestPath::new(&format!("{prefix}/{rel}")) {
                        pushed.push((t.clone(), path, body));
                    }
                }
            } else {
                pushed.push((t.clone(), to.path.clone(), bytes));
            }
            Ok(())
        })
    }

    fn put(&self, t: &Target, to: &PutFile, body: &Secret) -> Did {
        self.apply(|| -> Did {
            self.call(Call::Put(t.clone(), to.clone(), body.expose().len()))?;
            self.running(t, |m| {
                m.files
                    .insert(to.path.clone(), body.expose().as_bytes().to_vec());
                Ok(())
            })?;
            self.bodies.lock().unwrap_or_else(|e| e.into_inner()).push((
                t.clone(),
                to.path.clone(),
                body.expose().as_bytes().to_vec(),
            ));
            Ok(())
        })
        .map_err(|f| put_at_its_bound(f, t, to))
    }

    fn install_program(&self, t: &Target, from: &HostPath, name: &ProgramName) -> Did {
        self.apply(|| -> Did {
            self.call(Call::InstallProgram(t.clone(), from.clone(), name.clone()))?;
            let at = GuestPath::new(&format!("/usr/local/bin/{}", name.as_str()))
                .map_err(|e| Fault::Refused(Refusal::Invalid, Said::new(&e.to_string())))?;
            let bytes = std::fs::read(from.as_path()).unwrap_or_default();
            self.running(t, |m| {
                m.files.insert(at, bytes);
                Ok(())
            })
        })
    }

    fn read(&self, t: &Target, p: &GuestPath) -> Got<Option<Vec<u8>>> {
        self.call(Call::Read(t.clone(), p.clone()))?;
        self.running(t, |m| Ok(m.files.get(p).cloned()))
    }

    /// The file at `p` and everything under it, of a machine running or
    /// stopped: one not there is no failure.
    fn remove(&self, t: &Target, p: &GuestPath) -> Did {
        self.apply(|| -> Did {
            self.call(Call::Remove(t.clone(), p.clone()))?;
            let under = format!("{}/", p.as_str());
            self.there(t, |m| {
                m.files
                    .retain(|at, _| at != p && !at.as_str().starts_with(&under));
                Ok(())
            })
        })
    }

    fn remove_file(&self, t: &Target, p: &GuestPath) -> Got<bool> {
        self.apply(|| -> Got<bool> {
            self.call(Call::RemoveFile(t.clone(), p.clone()))?;
            let under = format!("{}/", p.as_str());
            self.there(t, |m| {
                if m.files.keys().any(|at| at.as_str().starts_with(&under)) {
                    return Err(Fault::Refused(
                        Refusal::Invalid,
                        said(t, "directory not empty"),
                    ));
                }
                Ok(m.files.remove(p).is_some())
            })
        })
    }

    fn pull(
        &self,
        t: &Target,
        from: &GuestPath,
        to: &HostPath,
        tree: bool,
        within: Duration,
    ) -> Did {
        self.apply(|| -> Did {
            self.call(Call::Pull(
                t.clone(),
                from.clone(),
                to.clone(),
                tree,
                within,
            ))?;
            let bytes = self.there(t, |m| {
                m.files
                    .get(from)
                    .cloned()
                    .ok_or_else(|| Fault::Refused(Refusal::Invalid, said(t, "no such file")))
            })?;
            if let Some(lay) = self.world().lays.get(from) {
                lay(to.as_path());
                return Ok(());
            }
            if tree {
                std::fs::create_dir_all(to.as_path())
            } else {
                std::fs::write(to.as_path(), bytes)
            }
            .map_err(|e| Fault::Refused(Refusal::Invalid, Said::new(&e.to_string())))
        })
    }

    fn ids(&self, t: &Target, user: &UserName) -> Got<Ids> {
        self.call(Call::Ids(t.clone(), user.clone()))?;
        self.running(t, |m| {
            m.users.get(user).copied().ok_or_else(|| {
                Fault::Refused(
                    Refusal::Invalid,
                    Said::new(&format!("no such user: {}", user.as_str())),
                )
            })
        })
    }

    fn root_disk(&self, m: &MachineName) -> Got<RootDisk> {
        self.call(Call::RootDiskUsed(m.clone()))?;
        self.there(&self.note_of(m), |m| {
            Ok(RootDisk {
                used: m.disk_used,
                stopped: m.other.is_none() && m.presence == Presence::Stopped,
            })
        })
    }
}

impl MachineHost for FakeMachines {
    fn version(&self) -> Got<Option<Version>> {
        self.call(Call::Version)?;
        Ok(self.world().version)
    }

    fn project(&self) -> Got<Option<String>> {
        self.call(Call::Project)?;
        Ok(self.world().project.clone())
    }

    fn pool(&self) -> Got<Option<Pool>> {
        self.call(Call::Pool)?;
        Ok(self.world().pool.then(|| Pool {
            name: "default".to_owned(),
        }))
    }

    fn pool_source(&self, pool: &Pool) -> Got<String> {
        self.call(Call::PoolSource(pool.name.clone()))?;
        match self.world().pool_sources.get(&pool.name).map(|s| s.trim()) {
            None => Err(Fault::NotFound(Said::new(&format!(
                "{}: no such pool",
                pool.name
            )))),
            Some("") => Err(odd(Op::PoolSource, "")),
            Some(source) => Ok(source.to_owned()),
        }
    }

    fn init_storage(&self) -> Did {
        self.apply(|| -> Did {
            self.call(Call::InitStorage)?;
            self.world().pool = true;
            Ok(())
        })
    }

    fn bridge(&self) -> Got<Option<Bridge>> {
        self.call(Call::Bridge)?;
        Ok(self.world().bridge.clone())
    }

    fn bridge_names(&self, at: Ipv4Addr) -> Got<Option<NameSuffix>> {
        self.call(Call::BridgeNames(at))?;
        Ok(self
            .world()
            .names
            .clone()
            .filter(|(_, a)| *a == at)
            .map(|(n, _)| n))
    }

    fn create_bridge(&self, spec: &BridgeSpec) -> Did {
        self.apply(|| -> Did {
            self.call(Call::CreateBridge(spec.clone()))?;
            let mut w = self.world();
            if w.bridge.is_some() {
                return Err(Fault::Refused(
                    Refusal::Exists,
                    Said::new("the bridge exists"),
                ));
            }
            w.bridge = Some(Bridge::At(spec.at, spec.prefix));
            w.names = spec.names.clone().map(|n| (n, spec.at));
            Ok(())
        })
    }

    fn set_bridge_names(&self, suffix: &NameSuffix, at: Ipv4Addr) -> Did {
        self.apply(|| -> Did {
            self.call(Call::SetBridgeNames(suffix.clone(), at))?;
            let mut w = self.world();
            if w.bridge.is_none() {
                return Err(Fault::NotFound(Said::new("no bridge")));
            }
            w.names = Some((suffix.clone(), at));
            Ok(())
        })
    }

    fn profile_on_bridge(&self) -> Got<bool> {
        self.call(Call::ProfileOnBridge)?;
        Ok(self.world().profile)
    }

    fn attach_profile(&self) -> Did {
        self.apply(|| -> Did {
            self.call(Call::AttachProfile)?;
            self.world().profile = true;
            Ok(())
        })
    }
}

impl BridgeProbe for FakeMachines {
    fn reach(&self, targets: &[Reach]) -> Got<Vec<(Reach, bool)>> {
        self.call(Call::Reach(targets.to_vec()))?;
        let w = self.world();
        Ok(targets
            .iter()
            .map(|t| (t.clone(), w.reachable.contains(t)))
            .collect())
    }
}
