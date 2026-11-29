//! How long each run of a factory's install may take on its machine, and
//! each Incus write the adapter carries within a bound of its own: a
//! launch, the bridge probe's launch, a resize, a change of the network
//! device, a push and a program's push and move. The adapter's other
//! writes, such as a delete or a note, are asked as questions, within
//! `create::ASK_BOUND`, but for a run and a pull, which take the bound
//! their caller gives. The one owner of these figures: create's steps on
//! the machine port name them, so do the steps on the host runner, the
//! adapter and the fake world. A run past its bound is killed and its step
//! fails as a change that may have happened; the install then puts the
//! factory's previous files back.
//!
//! The adapter's figures are not measured. A launch and a push keep the
//! 30 min the runner's flat bound gave them; the others are sized from
//! what each write does. IND-B1 measures them.

use std::time::Duration;

use crate::machines::GUEST_KILL_AFTER;

/// tehas's installer, `install.sh`, its check and `tehas update`: they build
/// tehas's programs and its sandbox image, on a host that may be busy.
/// Provisional: IND-B1 re-measures it on teddy at Incus 7.6.
pub const INSTALL_BOUND: Duration = Duration::from_secs(2 * 60 * 60);

/// `bootstrap.sh`, which builds the pinned tools.
/// Provisional: IND-B1 re-measures it on teddy at Incus 7.6.
pub const BOOTSTRAP_BOUND: Duration = Duration::from_secs(2 * 60 * 60);

/// `tehas setup`, which builds the sandbox image.
/// Provisional: IND-B1 re-measures it on teddy at Incus 7.6.
pub const SETUP_BOUND: Duration = Duration::from_secs(2 * 60 * 60);

/// `apt-get`: a refresh of the index, or the factory's packages from a slow
/// mirror.
/// Provisional: IND-B1 re-measures it on teddy at Incus 7.6.
pub const APT_BOUND: Duration = Duration::from_secs(30 * 60);

/// Any other run of the install: a few files, units or containers changed,
/// with room for a loaded host and the edge router's image.
/// Provisional: IND-B1 re-measures it on teddy at Incus 7.6.
pub const STEP_BOUND: Duration = Duration::from_secs(30 * 60);

/// An Incus launch: the image downloaded on its first use, unpacked, and the
/// machine started. The 30 min of the runner's flat bound it rode, until
/// IND-B1 measures a first download.
pub const LAUNCH_BOUND: Duration = Duration::from_secs(30 * 60);

/// The bridge probe's launch: Alpine's image is a few megabytes, and the
/// probe is a small ephemeral machine.
pub const PROBE_LAUNCH_BOUND: Duration = Duration::from_secs(5 * 60);

/// A machine's CPU and memory limits set: a config write the daemon applies
/// at once; the rest is room for a busy daemon.
pub const RESIZE_BOUND: Duration = Duration::from_secs(2 * 60);

/// A machine's network device overridden or set: a config write, as a
/// resize is.
pub const NIC_BOUND: Duration = Duration::from_secs(2 * 60);

/// A file or a tree, such as a release or a checkout, pushed into a machine
/// over the host's own socket. The 30 min of the runner's flat bound it
/// rode, until IND-B1 measures a large checkout's push.
pub const PUSH_BOUND: Duration = Duration::from_secs(30 * 60);

/// One program pushed into a machine: a single file of some tens of
/// megabytes.
pub const PROGRAM_PUSH_BOUND: Duration = Duration::from_secs(5 * 60);

/// The pushed program renamed over the one in use: one `mv` in the machine.
pub const PROGRAM_MOVE_BOUND: Duration = Duration::from_secs(2 * 60);

/// What a run's limit in the machine leaves under its bound past the
/// machine's own kill: time for the answer to come back.
pub const GUEST_MARGIN: Duration = Duration::from_secs(60);

/// The limit in the machine of a run bounded at `bound`: the machine ends
/// the run before the host stops waiting, so nothing of it is left running
/// there when the step fails. None for a bound too short to leave one.
pub fn guest_limit(bound: Duration) -> Option<Duration> {
    bound
        .checked_sub(GUEST_KILL_AFTER + GUEST_MARGIN)
        .filter(|d| *d >= Duration::from_secs(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_is_ended_in_the_machine_before_the_host_stops_waiting() {
        for bound in [
            INSTALL_BOUND,
            BOOTSTRAP_BOUND,
            SETUP_BOUND,
            APT_BOUND,
            STEP_BOUND,
        ] {
            let limit = guest_limit(bound).unwrap();
            assert!(limit + GUEST_KILL_AFTER < bound, "{bound:?}");
        }
        assert_eq!(guest_limit(Duration::from_secs(90)), None);
        assert_eq!(guest_limit(INSTALL_BOUND), Some(Duration::from_secs(7110)));
    }
}
