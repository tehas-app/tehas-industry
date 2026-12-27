//! How long each run of a factory's install may take on its machine. The
//! one owner of these figures: create's steps on the machine port name them,
//! and so do the steps on the host runner. A run past its bound is killed
//! and its step fails as a change that may have happened; the install then
//! puts the factory's previous files back. The bound on a question and on
//! each write the Incus adapter carries within a bound of its own are the
//! machine port's (`machines::call_bounds`), where the fake world names
//! them too.

use std::time::Duration;

use crate::machines::GUEST_KILL_AFTER;

/// tehas's installer, `install.sh`, its check and `tehas update`: they build
/// tehas's programs and its sandbox image, on a host that may be busy.
/// Provisional: IND-B1 re-measures it on a real host at Incus 7.6.
pub const INSTALL_BOUND: Duration = Duration::from_secs(2 * 60 * 60);

/// `bootstrap.sh`, which builds the pinned tools.
/// Provisional: IND-B1 re-measures it on a real host at Incus 7.6.
pub const BOOTSTRAP_BOUND: Duration = Duration::from_secs(2 * 60 * 60);

/// `tehas setup`, which builds the sandbox image.
/// Provisional: IND-B1 re-measures it on a real host at Incus 7.6.
pub const SETUP_BOUND: Duration = Duration::from_secs(2 * 60 * 60);

/// `apt-get`: a refresh of the index, or the factory's packages from a slow
/// mirror.
/// Provisional: IND-B1 re-measures it on a real host at Incus 7.6.
pub const APT_BOUND: Duration = Duration::from_secs(30 * 60);

/// Any other run of the install: a few files, units or containers changed,
/// with room for a loaded host and the edge router's image.
/// Provisional: IND-B1 re-measures it on a real host at Incus 7.6.
pub const STEP_BOUND: Duration = Duration::from_secs(30 * 60);

/// Each run that puts a factory's previous files back: a few renames. The
/// machine ends it 90 seconds before ([`guest_limit`]).
pub const PUT_BACK_BOUND: Duration = Duration::from_secs(4 * 60);

/// How long the unit of a create or upgrade that is asked to end may take
/// before systemd kills it.
pub const END_FOR: Duration = Duration::from_secs(15 * 60);

/// What of [`END_FOR`] all calls of the machine port share, from the interrupt
/// on, one that was at work then among them. The rest is for the words, the
/// lock and the last kill.
pub const AFTER_INTERRUPT: Duration = Duration::from_secs(12 * 60);

const _: () = assert!(AFTER_INTERRUPT.as_secs() < END_FOR.as_secs());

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
