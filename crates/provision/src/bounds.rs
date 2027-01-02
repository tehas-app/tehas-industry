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
/// tehas's programs and its sandbox image, on a host that may be busy. One
/// update does all of it in turn. This is over the limits that tehas's
/// `release.rs` and `finish.rs` name, the download, the install and the image
/// build among them, each counted once. An update can spend more: other files
/// have limits too, and some steps run more than once.
/// Provisional: IND-B1 re-measures it on a real host at Incus 7.6.
pub const INSTALL_BOUND: Duration = Duration::from_secs(3 * 60 * 60);

/// `bootstrap.sh`, which builds the pinned tools, and then the sandbox image
/// where that is not on the pi-rukas followed.
/// Provisional: IND-B1 re-measures it on a real host at Incus 7.6.
pub const BOOTSTRAP_BOUND: Duration = Duration::from_secs(3 * 60 * 60);

/// `tehas setup`, which installs and builds the sandbox image as an update does.
/// Provisional: IND-B1 re-measures it on a real host at Incus 7.6.
pub const SETUP_BOUND: Duration = Duration::from_secs(3 * 60 * 60);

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
        assert_eq!(
            guest_limit(INSTALL_BOUND),
            Some(Duration::from_secs(10_710))
        );
    }

    /// The seconds of each `const <NAME>_LIMIT: u32` of a file of tehas's update.
    fn limits(file: &str) -> Vec<(&str, u64)> {
        file.lines()
            .filter_map(|l| {
                let (_, named) = l.split_once("const ")?;
                let (name, secs) = named.split_once(": u32 = ")?;
                let secs = secs.trim_end_matches(';').parse().expect("a plain number");
                name.ends_with("_LIMIT").then_some((name, secs))
            })
            .collect()
    }

    /// An update fetches, installs and builds the image in one call, setup does
    /// the last two, and bootstrap.sh can build the image as well. Counted are the
    /// limits named in two files of the update that industry carries, each once:
    /// not those of its other files, and not a step that runs again.
    #[test]
    fn an_install_outlasts_the_limits_of_its_parts_added_up() {
        // The image build has two hours from tehas v2.4.0-alpha.8 on, and a
        // factory may go to a release after the one carried here.
        const BUILD: u64 = 2 * 60 * 60;
        let of = [
            limits(include_str!(
                "../../../vendor/tehas/console/ops/src/update/release.rs"
            )),
            limits(include_str!(
                "../../../vendor/tehas/console/ops/src/update/finish.rs"
            )),
        ]
        .concat();
        for name in ["DOWNLOAD_LIMIT", "INSTALL_LIMIT", "BUILD_LIMIT"] {
            assert!(of.iter().any(|(n, _)| *n == name), "{name} is not there");
        }
        let parts = of.iter().map(|(name, secs)| match *name {
            "BUILD_LIMIT" => BUILD.max(*secs),
            _ => *secs,
        });
        let all = Duration::from_secs(parts.sum());
        for bound in [INSTALL_BOUND, SETUP_BOUND, BOOTSTRAP_BOUND] {
            let limit = guest_limit(bound).unwrap();
            assert!(limit > all, "{limit:?} for parts of {all:?}: {of:?}");
        }
    }
}
