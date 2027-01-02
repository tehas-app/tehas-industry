//! The port's traits. They are sync, like their callers.

use std::net::Ipv4Addr;
use std::time::Duration;

use super::{
    Boot, Bridge, BridgeSpec, Did, Force, Got, GuestFile, GuestPath, HostCommand, HostPath, Ids,
    Lease, Limits, MachineName, MachineSpec, NameSuffix, Nic, Note, OwnNic, Pool, Presence,
    ProgramName, PutFile, Ran, Reach, RootDisk, Run, Secret, Service, Size, Status, Target,
    UserName, Version,
};

/// Reads only. The doctor and the upgrade read through this.
pub trait MachineState {
    /// A machine that is not there is `Ok(Missing)`, never an error.
    fn state(&self, t: &Target) -> Got<Presence>;
    /// The state with a status the port does not name kept by its word. A
    /// state that does not read at all is `Unread`.
    fn status(&self, t: &Target) -> Got<Status>;
    /// Whether a machine of the name is on the host, in any state. Strict:
    /// only an answer says yes or no, and a read that fails is a fault,
    /// never "not there", whatever words the failure has.
    fn exists(&self, t: &Target) -> Got<bool>;
}

/// The machines: made, started, stopped, changed and run in.
pub trait Machines: MachineState {
    /// `Refused(Exists)` when it is there.
    fn launch(&self, t: &Target, spec: &MachineSpec) -> Did;
    /// A machine that runs already is `Ok`.
    fn start(&self, t: &Target) -> Did;
    fn stop(&self, t: &Target) -> Did;
    /// `Refused(Running)` without `force`.
    fn delete(&self, t: &Target, force: Force) -> Did;
    /// Asks until the machine has booted, for at most `limit`. Each state
    /// it is seen in on the way is given to `seen`, once, as it changes.
    fn wait_booted(&self, t: &Target, limit: Duration, seen: &mut dyn FnMut(&str)) -> Got<Boot>;
    /// Its limits. A limit not set is none, never a failure.
    fn limits(&self, t: &Target) -> Got<Limits>;
    fn resize(&self, t: &Target, to: Size) -> Did;
    /// None while the machine's device is its profile's.
    fn nic(&self, t: &Target) -> Got<Option<Nic>>;
    /// Makes the device the machine's own when it is still its profile's,
    /// then sets it to `nic`.
    fn set_nic(&self, t: &Target, nic: &Nic) -> Got<OwnNic>;
    /// Shows the machine the host's folder `from` at `at`, read only: what the
    /// host changes there the machine sees at once. It is the one folder that a
    /// machine is shown, and a host without it still starts the machine. One
    /// that is shown another now, or at another place, is shown this one instead.
    fn show(&self, t: &Target, from: &HostPath, at: &GuestPath) -> Did;
    /// The folder of the host that the machine is shown read only, and where. One
    /// that it could write in is none.
    fn shown(&self, t: &Target) -> Got<Option<(HostPath, GuestPath)>>;
    /// The IPv4 addresses on the bridge that the host gave to its machines or
    /// holds for them. An address that a person fixed inside a machine is in none.
    fn leases(&self) -> Got<Vec<Lease>>;
    /// Stops the machine whether it wants to or not: asked to shut down, and
    /// ended by force when it doesn't within the bound. Not for one that may
    /// run a cycle.
    fn stop_hard(&self, t: &Target) -> Did;
    /// Takes the network card out of a stopped machine: its address is free
    /// for another at once, and started again it has no network. Taking the
    /// fixed address off is not enough, as the host leases it the same one
    /// again. False when it has no card already.
    fn unplug(&self, t: &Target) -> Got<bool>;
    /// Puts the network card back that [`Machines::unplug`] took out, as the
    /// profile has it, of a stopped machine: its address and its filter are
    /// set before the machine starts. False when it has one.
    fn plug_in(&self, t: &Target) -> Got<bool>;
    /// The containers on the host that were launched for an annex, running or
    /// stopped, whether the settings still have it or not.
    fn annexes(&self) -> Got<Vec<Service>>;
    /// None when the note is not set.
    fn note(&self, m: &MachineName, n: Note) -> Got<Option<String>>;
    fn set_note(&self, m: &MachineName, n: Note, text: &str) -> Did;
    fn clear_note(&self, m: &MachineName, n: Note) -> Did;
    /// A command that exits non-zero in the machine is `Ok(Ran)`. A run that
    /// keeps its first line tells the machine's own refusal (missing,
    /// stopped) from the command's exit. A run that streams keeps no
    /// standard error, so there a refusal reads as the command's exit 1, as
    /// a step of today reads it.
    fn exec(&self, t: &Target, run: &Run) -> Got<Ran>;
    /// `run`, which names no input of its own, with `input` on its standard
    /// input. One that ends before it read all of it has ended as it says.
    fn exec_with(&self, t: &Target, run: &Run, input: &[u8]) -> Got<Ran>;
    /// `run` with the output of `feed`, run on the host, on its standard
    /// input. Either side failing fails it.
    fn run_fed(&self, feed: &HostCommand, t: &Target, run: &Run) -> Got<Ran>;
    /// The host's file at `to`, or with `tree` its directory, or a file with
    /// the name and the mode it has, in `to`.
    fn push(&self, t: &Target, from: &HostPath, to: &GuestFile, tree: bool) -> Did;
    /// `body` written beside `to` and renamed over it, so a reader never
    /// sees half of it, by root or by the user it belongs to.
    fn put(&self, t: &Target, to: &PutFile, body: &Secret) -> Did;
    /// The program at `from` as `/usr/local/bin/<name>`, put in place in
    /// one rename.
    fn install_program(&self, t: &Target, from: &HostPath, name: &ProgramName) -> Did;
    /// A file that is not there is `Ok(None)`.
    fn read(&self, t: &Target, p: &GuestPath) -> Got<Option<Vec<u8>>>;
    /// The machine's file at `p`, or its folder with everything in it,
    /// taken away whether the machine runs or is stopped (#2528). A path
    /// that is not there is `Ok`.
    fn remove(&self, t: &Target, p: &GuestPath) -> Did;
    /// The machine's one file at `p` taken away, whether the machine runs or
    /// is stopped, and whether it was there. A link is taken away itself, and
    /// a folder that holds anything is refused.
    fn remove_file(&self, t: &Target, p: &GuestPath) -> Got<bool>;
    /// The machine's file, or with `tree` its directory, at `to` on the host.
    fn pull(
        &self,
        t: &Target,
        from: &GuestPath,
        to: &HostPath,
        tree: bool,
        within: Duration,
    ) -> Did;
    fn ids(&self, t: &Target, user: &UserName) -> Got<Ids>;
    /// Bytes the machine's root disk holds, and whether the machine is
    /// stopped. A state that names no figure is
    /// [`super::RootUsage::NotKnown`], as one whose pool keeps none; a figure
    /// that does not read is `Unread`.
    fn root_disk(&self, m: &MachineName) -> Got<RootDisk>;
}

/// A port borrowed answers as the port: a runner hands its machines out by
/// reference.
impl<M: MachineState + ?Sized> MachineState for &M {
    fn state(&self, t: &Target) -> Got<Presence> {
        (**self).state(t)
    }
    fn status(&self, t: &Target) -> Got<Status> {
        (**self).status(t)
    }
    fn exists(&self, t: &Target) -> Got<bool> {
        (**self).exists(t)
    }
}

impl<M: Machines + ?Sized> Machines for &M {
    fn launch(&self, t: &Target, spec: &MachineSpec) -> Did {
        (**self).launch(t, spec)
    }
    fn start(&self, t: &Target) -> Did {
        (**self).start(t)
    }
    fn stop(&self, t: &Target) -> Did {
        (**self).stop(t)
    }
    fn delete(&self, t: &Target, force: Force) -> Did {
        (**self).delete(t, force)
    }
    fn wait_booted(&self, t: &Target, limit: Duration, seen: &mut dyn FnMut(&str)) -> Got<Boot> {
        (**self).wait_booted(t, limit, seen)
    }
    fn limits(&self, t: &Target) -> Got<Limits> {
        (**self).limits(t)
    }
    fn resize(&self, t: &Target, to: Size) -> Did {
        (**self).resize(t, to)
    }
    fn nic(&self, t: &Target) -> Got<Option<Nic>> {
        (**self).nic(t)
    }
    fn set_nic(&self, t: &Target, nic: &Nic) -> Got<OwnNic> {
        (**self).set_nic(t, nic)
    }
    fn show(&self, t: &Target, from: &HostPath, at: &GuestPath) -> Did {
        (**self).show(t, from, at)
    }
    fn shown(&self, t: &Target) -> Got<Option<(HostPath, GuestPath)>> {
        (**self).shown(t)
    }
    fn leases(&self) -> Got<Vec<Lease>> {
        (**self).leases()
    }
    fn stop_hard(&self, t: &Target) -> Did {
        (**self).stop_hard(t)
    }
    fn unplug(&self, t: &Target) -> Got<bool> {
        (**self).unplug(t)
    }
    fn plug_in(&self, t: &Target) -> Got<bool> {
        (**self).plug_in(t)
    }
    fn annexes(&self) -> Got<Vec<Service>> {
        (**self).annexes()
    }
    fn note(&self, m: &MachineName, n: Note) -> Got<Option<String>> {
        (**self).note(m, n)
    }
    fn set_note(&self, m: &MachineName, n: Note, text: &str) -> Did {
        (**self).set_note(m, n, text)
    }
    fn clear_note(&self, m: &MachineName, n: Note) -> Did {
        (**self).clear_note(m, n)
    }
    fn exec(&self, t: &Target, run: &Run) -> Got<Ran> {
        (**self).exec(t, run)
    }
    fn exec_with(&self, t: &Target, run: &Run, input: &[u8]) -> Got<Ran> {
        (**self).exec_with(t, run, input)
    }
    fn run_fed(&self, feed: &HostCommand, t: &Target, run: &Run) -> Got<Ran> {
        (**self).run_fed(feed, t, run)
    }
    fn push(&self, t: &Target, from: &HostPath, to: &GuestFile, tree: bool) -> Did {
        (**self).push(t, from, to, tree)
    }
    fn put(&self, t: &Target, to: &PutFile, body: &Secret) -> Did {
        (**self).put(t, to, body)
    }
    fn install_program(&self, t: &Target, from: &HostPath, name: &ProgramName) -> Did {
        (**self).install_program(t, from, name)
    }
    fn read(&self, t: &Target, p: &GuestPath) -> Got<Option<Vec<u8>>> {
        (**self).read(t, p)
    }
    fn remove(&self, t: &Target, p: &GuestPath) -> Did {
        (**self).remove(t, p)
    }
    fn remove_file(&self, t: &Target, p: &GuestPath) -> Got<bool> {
        (**self).remove_file(t, p)
    }
    fn pull(
        &self,
        t: &Target,
        from: &GuestPath,
        to: &HostPath,
        tree: bool,
        within: Duration,
    ) -> Did {
        (**self).pull(t, from, to, tree, within)
    }
    fn ids(&self, t: &Target, user: &UserName) -> Got<Ids> {
        (**self).ids(t, user)
    }
    fn root_disk(&self, m: &MachineName) -> Got<RootDisk> {
        (**self).root_disk(m)
    }
}

/// The host's side: its tools, storage, bridge and profile.
pub trait MachineHost {
    /// None when the tools are not installed or do not say.
    fn version(&self) -> Got<Option<Version>>;
    /// The project the host's machine tools have selected for their client.
    /// None when the host cannot show it.
    fn project(&self) -> Got<Option<String>>;
    fn pool(&self) -> Got<Option<Pool>>;
    /// Where on the host `pool` keeps its data: a path, never empty.
    fn pool_source(&self, pool: &Pool) -> Got<String>;
    fn init_storage(&self) -> Did;
    /// None when the host cannot show it.
    fn bridge(&self) -> Got<Option<Bridge>>;
    /// The suffix whose names the bridge at `at` answers with its own
    /// address, when its rules are the ones industry writes for one; None
    /// for no rules or any others.
    fn bridge_names(&self, at: Ipv4Addr) -> Got<Option<NameSuffix>>;
    fn create_bridge(&self, spec: &BridgeSpec) -> Did;
    fn set_bridge_names(&self, suffix: &NameSuffix, at: Ipv4Addr) -> Did;
    /// Whether the default profile puts machines on the bridge.
    fn profile_on_bridge(&self) -> Got<bool>;
    fn attach_profile(&self) -> Did;
}

/// From a throwaway machine on the bridge, what it can reach. The machine is
/// removed after.
pub trait BridgeProbe {
    fn reach(&self, targets: &[Reach]) -> Got<Vec<(Reach, bool)>>;
}

impl<M: MachineHost + ?Sized> MachineHost for &M {
    fn version(&self) -> Got<Option<Version>> {
        (**self).version()
    }
    fn project(&self) -> Got<Option<String>> {
        (**self).project()
    }
    fn pool(&self) -> Got<Option<Pool>> {
        (**self).pool()
    }
    fn pool_source(&self, pool: &Pool) -> Got<String> {
        (**self).pool_source(pool)
    }
    fn init_storage(&self) -> Did {
        (**self).init_storage()
    }
    fn bridge(&self) -> Got<Option<Bridge>> {
        (**self).bridge()
    }
    fn bridge_names(&self, at: Ipv4Addr) -> Got<Option<NameSuffix>> {
        (**self).bridge_names(at)
    }
    fn create_bridge(&self, spec: &BridgeSpec) -> Did {
        (**self).create_bridge(spec)
    }
    fn set_bridge_names(&self, suffix: &NameSuffix, at: Ipv4Addr) -> Did {
        (**self).set_bridge_names(suffix, at)
    }
    fn profile_on_bridge(&self) -> Got<bool> {
        (**self).profile_on_bridge()
    }
    fn attach_profile(&self) -> Did {
        (**self).attach_profile()
    }
}

impl<P: BridgeProbe + ?Sized> BridgeProbe for &P {
    fn reach(&self, targets: &[Reach]) -> Got<Vec<(Reach, bool)>> {
        (**self).reach(targets)
    }
}
